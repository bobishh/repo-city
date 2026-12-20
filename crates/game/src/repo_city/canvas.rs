//! Viewport-sized comparison canvas shared by the city and library tablets.
mod annotation;
mod content;
mod focus;
#[cfg(target_arch = "wasm32")]
mod geometry;
mod interaction;
mod model;
mod view;
mod wrap;

use bevy::{
    input::{ButtonState, keyboard::KeyboardInput, mouse::MouseScrollUnit},
    ui::UiTargetCamera,
    window::{CursorIcon, SystemCursorIcon},
};
use std::collections::HashMap;

use super::*;
use annotation::{Document, Selection};
use content::Content;
use model::{Book, Scope};

#[derive(Clone, Eq, PartialEq)]
struct SourceAnchor {
    path: String,
    line: Option<usize>,
    before: bool,
}

const RAISE: f32 = 0.38;
const EXPAND: f32 = 0.25;
const FULL: f32 = RAISE + EXPAND;

pub(super) enum Open {
    Changed,
    Diff(String, Option<usize>, bool),
    Files(Vec<String>),
    Choose,
    Connections,
    Resume,
    CloseTab,
}

#[derive(Default)]
enum Dialog {
    #[default]
    None,
    Canvases(Option<Vec<String>>),
    New(Vec<String>),
    Document(Document),
    Connection(usize),
    Paths {
        query: String,
        selected: HashSet<String>,
        offset: usize,
    },
}

#[derive(Component, Clone)]
enum Action {
    Close,
    Canvases,
    Choose,
    New,
    Use(usize),
    Create,
    Cancel,
    SourcePage(isize),
    Toggle(String),
    Add,
    Tile(String),
    Hunk(String, bool),
    ExpandContext(String, std::ops::Range<usize>),
    Scroll(String, isize),
    Zoom(f32, Vec2),
    Pan(Vec2),
    Resize(String, model::Axis, f32),
    Select(Selection),
    Comment,
    SaveComment,
    EditLines,
    Overview,
    Connection(usize),
    ConnectionCity,
    RemoveConnection(usize),
}

#[derive(Resource, Default)]
pub(super) struct Canvas {
    request: Option<Open>,
    book: Option<Book>,
    contents: HashMap<String, Content>,
    focus: Option<String>,
    reading: focus::Reading,
    tile_dragged: bool,
    divider_cursor: bool,
    related: Vec<String>,
    connection_mode: bool,
    tab_open: bool,
    connection_edges: Vec<repo_world::links::connection::Edge>,
    connection_version: Option<u64>,
    selection: Option<Selection>,
    document_rendered: bool,
    document_input: Option<Entity>,
    document_feedback: Option<Entity>,
    #[cfg(target_arch = "wasm32")]
    pending_edit: Option<Selection>,
    overview: bool,
    reveal: Option<SourceAnchor>,
    last_reveal: Option<SourceAnchor>,
    pending_reveal: Option<SourceAnchor>,
    return_to_scene: bool,
    dialog: Dialog,
    name: String,
    status: String,
    target: bool,
    elapsed: f32,
    root: Option<Entity>,
    camera: Option<Entity>,
    body: Option<Entity>,
    actions: Vec<Action>,
    dirty: bool,
    pan_dirty: bool,
    save_pending: bool,
    save_age: f32,
    shown_in_tablet: bool,
}

pub(super) fn open(commands: &mut Commands, request: Open) {
    commands.queue(move |world: &mut World| {
        if let Some(mut canvas) = world.get_resource_mut::<Canvas>() {
            match request {
                Open::CloseTab => canvas.tab_open = false,
                Open::Resume if !canvas.tab_open => {}
                request => canvas.request = Some(request),
            }
        }
    });
}

/// Return to VibePad while retaining the canvas tab and its current position.
pub(super) fn suspend(commands: &mut Commands) {
    commands.queue(|world: &mut World| {
        if let Some(mut canvas) = world.get_resource_mut::<Canvas>() {
            canvas.actions.push(Action::Close);
        }
    });
}

pub(super) fn open_diff(
    commands: &mut Commands,
    file: &repo_world::File,
    line: Option<usize>,
    before: bool,
) {
    open(commands, Open::Diff(file.path.clone(), line, before));
}

pub(super) fn active(canvas: Option<Res<Canvas>>) -> bool {
    canvas.is_some_and(|canvas| canvas.is_open())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = repoCity, js_name = canvasTab)]
    fn publish_canvas_tab(title: &str);
    #[wasm_bindgen(js_namespace = repoCity, js_name = dismissTablet)]
    fn dismiss_browser_tablet();
}

impl Canvas {
    pub(super) fn tab_name(&self, repo: &Repository) -> Option<&str> {
        let book = self.book.as_ref().filter(|_| self.tab_open)?;
        let scope = if self.connection_mode {
            Scope::connections(repo)
        } else {
            Scope::for_repository(repo)
        };
        (book.scope() == &scope).then(|| {
            if self.connection_mode {
                "Connections canvas"
            } else {
                book.active().name.as_str()
            }
        })
    }

    pub(super) fn is_open(&self) -> bool {
        self.request.is_some() || self.target || self.elapsed > 0.
    }

    pub(super) fn typing(&self) -> bool {
        self.target
            && matches!(
                self.dialog,
                Dialog::New(_) | Dialog::Paths { .. } | Dialog::Document(_)
            )
    }

    pub(super) fn raises_tablet(&self) -> bool {
        self.request.is_some() || self.target || self.elapsed > RAISE
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn animating(&self) -> bool {
        self.elapsed != if self.target { FULL } else { 0. } || self.reading.moving()
    }

    pub(super) fn hides_tablet(&self) -> bool {
        self.elapsed >= FULL
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn smoke_shows(&self, path: &str) -> bool {
        self.hides_tablet() && self.model().tiles.iter().any(|tile| tile.path == path)
    }

    pub(super) fn overlay_camera(&self) -> Option<Entity> {
        self.camera.filter(|_| self.hides_tablet())
    }

    pub(super) fn reading_path(&self) -> Option<&str> {
        if self.target {
            self.focus.as_deref()
        } else {
            None
        }
    }

    fn layout(&self, size: Vec2) -> view::Layout {
        view::Layout::new(size, self.model(), &self.reading)
    }

    fn metadata_only(&self, path: &str) -> bool {
        self.contents.get(path).is_some_and(Content::metadata_only)
    }

    fn advance_presentation(&mut self, size: Vec2, dt: f32, changed: bool) -> bool {
        if changed {
            self.update_presentation_targets(size);
        }
        let moved = self.reading.advance(dt);
        if moved && !self.reading.moving() {
            let Self { book, reading, .. } = self;
            reading.discard_base(&book.as_ref().unwrap().active().tiles);
            if !self.overview {
                let pan = self.reading.pan(self.model().pan.into()).to_array();
                if pan != self.model().pan {
                    self.model_mut().pan = pan;
                    self.save_layout();
                }
            }
        }
        moved
    }

    fn update_presentation_targets(&mut self, size: Vec2) {
        let layout = self.layout(size);
        let tiles = &self.model().tiles;
        let metadata: Vec<_> = tiles
            .iter()
            .map(|tile| self.metadata_only(&tile.path))
            .collect();
        let mut field: Vec<_> = tiles
            .iter()
            .zip(&metadata)
            .map(|(tile, &metadata_only)| {
                let mut rect = tile.rect().unwrap();
                if metadata_only {
                    rect.size = rect.size.min(Vec2::new(260., 85.));
                }
                rect
            })
            .collect();
        let fit = if self.overview {
            view::overview_field(
                &mut field,
                &metadata,
                layout.viewport,
                self.reading.overview_scale,
            )
        } else {
            None
        };
        let tracked = self
            .reading
            .tracking
            .as_ref()
            .and_then(|path| tiles.iter().position(|tile| &tile.path == path));
        let next = tracked
            .map(|index| layout.pan_to(field[index]))
            .or_else(|| self.reading.fitting.then_some(fit).flatten());
        let Self { book, reading, .. } = self;
        reading.retarget(&book.as_ref().unwrap().active().tiles, &field);
        if let Some(next) = next {
            reading.move_to(layout.pan, next);
        }
    }

    fn prepare_reading(&mut self, size: Vec2) {
        let layout = self.layout(size);
        let tiles = &self.model().tiles;
        let readable = self.model().zoom >= 0.75
            && tiles.iter().enumerate().any(|(index, tile)| {
                let (point, extent) = layout.rect(tiles, index);
                let visible = (point + extent).min(layout.viewport) - point.max(Vec2::ZERO);
                !self.metadata_only(&tile.path)
                    && point.y >= 0.
                    && visible
                        .cmpge(Vec2::new(230., 130.).min(layout.viewport * 0.8))
                        .all()
            });
        if readable {
            return;
        }
        if let Some(rect) = tiles
            .iter()
            .find(|tile| !self.metadata_only(&tile.path))
            .and_then(model::Tile::rect)
        {
            // An old zoomed-out collection must reopen as readable code, not as strips.
            if self.model().zoom < 0.75 {
                self.model_mut().zoom = 1.;
                self.save_layout();
            }
            self.model_mut().pan = self.layout(size).pan_to(rect).to_array();
        }
    }

    fn clear_divider_cursor(&mut self, commands: &mut Commands, window: Entity) {
        if std::mem::take(&mut self.divider_cursor) {
            commands.entity(window).remove::<CursorIcon>();
        }
    }

    pub(super) fn show_change(&mut self, path: &str, line: Option<usize>) {
        self.queue_anchor(path, line, false);
    }

    pub(super) fn show_anchor(&mut self, path: &str, line: usize, before: bool) -> bool {
        if !self.target {
            return false;
        }
        self.reveal = Some(SourceAnchor {
            path: path.to_owned(),
            line: Some(line),
            before,
        });
        true
    }

    fn queue_anchor(&mut self, path: &str, line: Option<usize>, before: bool) -> bool {
        if !self.target {
            return false;
        }
        let anchor = SourceAnchor {
            path: path.to_owned(),
            line,
            before,
        };
        if self.last_reveal.as_ref() != Some(&anchor) {
            self.reveal = Some(anchor);
        }
        true
    }

    fn model(&self) -> &model::Canvas {
        self.book.as_ref().unwrap().active()
    }

    fn model_mut(&mut self) -> &mut model::Canvas {
        self.book.as_mut().unwrap().active_mut()
    }

    fn save(&mut self) {
        self.save_pending = false;
        self.save_age = 0.;
        if let Some(book) = self.book.as_ref()
            && let Err(error) = book.save()
        {
            self.status = error;
            self.dirty = true;
        }
    }

    fn edit(&mut self) {
        self.dirty = true;
        self.save_layout();
    }

    fn save_layout(&mut self) {
        self.save_pending = true;
        self.save_age = 0.;
    }
}

pub(super) fn register(app: &mut App) {
    let tablet_pose = android::show_tablet.after(review_notes::refresh);
    #[cfg(not(target_arch = "wasm32"))]
    let tablet_pose = tablet_pose.after(review_tablet::update);
    app.init_resource::<Canvas>()
        .add_systems(Update, tablet_pose.run_if(repository_picker::has_city));
    #[cfg(target_arch = "wasm32")]
    app.add_systems(
        PostUpdate,
        geometry::publish.after(bevy::ui::UiSystems::PostLayout),
    );
    app.add_systems(
        Update,
        (update, input, view::render, view::world_camera)
            .chain()
            .after(android::show_tablet)
            .before(tablet_display::toggle),
    );
}

fn update(
    mut canvas: ResMut<Canvas>,
    repo: Res<Repo>,
    review: Res<review_notes::Review>,
    time: Res<Time>,
    mut commands: Commands,
    mut previous_window: Local<Vec2>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut pilots: Query<&mut Pilot, PlayerCamera>,
    mut progress: Option<ResMut<progress::Progress>>,
    connections: Option<Res<connections::Connections>>,
    #[cfg(target_arch = "wasm32")] mut source_version: Local<u32>,
    #[cfg(target_arch = "wasm32")] mut browser_tab: Local<Option<String>>,
) {
    #[cfg(target_arch = "wasm32")]
    {
        let title = canvas.tab_name(&repo.0);
        if browser_tab.as_deref() != title {
            publish_canvas_tab(title.unwrap_or_default());
            *browser_tab = title.map(str::to_owned);
        }
    }
    if !canvas.is_open() {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let size = Vec2::new(window.width(), window.height());
    if *previous_window != size {
        *previous_window = size;
        canvas.dirty = true;
    }
    if canvas.request.is_some() || repo.is_changed() {
        if repo.is_changed() {
            canvas.contents.retain(|path, content| {
                !content.metadata_only()
                    || content.matches(
                        repo.0
                            .files
                            .binary_search_by(|file| file.path.cmp(path))
                            .ok()
                            .map(|index| &repo.0.files[index]),
                    )
            });
        }
        if let Some(request) = &canvas.request
            && !matches!(request, Open::Resume)
        {
            canvas.connection_mode = matches!(request, Open::Connections);
        }
        let scope = if canvas.connection_mode {
            Scope::connections(&repo.0)
        } else {
            Scope::for_repository(&repo.0)
        };
        if canvas
            .book
            .as_ref()
            .is_none_or(|book| book.scope() != &scope)
        {
            if canvas.save_pending {
                canvas.save();
            }
            let (book, error) = Book::open(scope, &repo.0);
            canvas.book = Some(book);
            canvas.status = error.unwrap_or_default();
            canvas.connection_version = None;
            canvas.contents.clear();
            canvas.pending_reveal = None;
            canvas.focus = None;
            canvas.reading = default();
            canvas.selection = None;
            canvas.dialog = Dialog::None;
            canvas.dirty = true;
        } else {
            if canvas.book.as_mut().unwrap().refresh(&repo.0) {
                canvas.edit();
            }
            if canvas
                .selection
                .as_ref()
                .is_some_and(|selection| selection.index(&repo.0).is_err())
            {
                canvas.selection = None;
            }
            canvas.dirty = true;
        }
    }
    if canvas.connection_mode
        && let Some(connections) = connections.as_deref()
    {
        let version = connections.version();
        if canvas.connection_version != Some(version) {
            let edges = connections.saved().edges().to_vec();
            if matches!(canvas.dialog, Dialog::Connection(_)) && canvas.connection_edges != edges {
                canvas.dialog = Dialog::None;
            }
            if let Some(book) = canvas.book.as_mut()
                && book.project_connections(&repo.0, &edges)
            {
                canvas.edit();
            }
            canvas.connection_edges = edges;
            canvas.connection_version = Some(version);
            canvas.dirty = true;
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let current = repo_world::browser_source_version();
        if *source_version != current {
            *source_version = current;
            let mut pending = false;
            for content in canvas.contents.values_mut() {
                pending |= content.retry_if_pending();
            }
            canvas.dirty |= pending;
            if let Some(selection) = canvas.pending_edit.take() {
                start_edit(&mut canvas, &repo.0, &selection);
            }
        }
    }
    let mut opening = false;
    if let Some(request) = canvas.request.take() {
        let resume = matches!(request, Open::Resume);
        opening = !canvas.target;
        if !canvas.target {
            canvas.shown_in_tablet = review.tablet_open;
            canvas.last_reveal = None;
            if canvas.shown_in_tablet {
                canvas.elapsed = canvas.elapsed.max(RAISE);
            }
            if let Ok(mut pilot) = pilots.single_mut() {
                pilot.captured = false;
                pilot.fire_ready = false;
                pilot.firing = false;
                pilot.shot = false;
            }
            browser_open(true);
        }
        canvas.target = true;
        canvas.tab_open = true;
        if !resume {
            canvas.overview = false;
            canvas.reading = default();
        }
        canvas.tile_dragged = false;
        canvas.selection = None;
        canvas.dialog = Dialog::None;
        canvas.pending_reveal = None;
        canvas.return_to_scene = !canvas.shown_in_tablet && matches!(request, Open::Files(_));
        match request {
            Open::Changed | Open::Diff(..) => {
                if canvas.book.as_mut().unwrap().select(0) {
                    canvas.edit();
                }
                canvas.focus = None;
                if let Open::Diff(path, line, before) = request {
                    if let Some(progress) = progress.as_deref_mut()
                        && let Ok(index) =
                            repo.0.files.binary_search_by(|file| file.path.cmp(&path))
                    {
                        progress.visit(index, &repo.0.files[index], true);
                    }
                    canvas.reveal = Some(SourceAnchor { path, line, before });
                }
            }
            Open::Files(paths) => canvas.dialog = Dialog::Canvases(Some(paths)),
            Open::Choose => canvas.dialog = path_dialog(),
            Open::Connections => canvas.focus = None,
            Open::Resume => opening = false,
            Open::CloseTab => unreachable!(),
        }
        canvas.dirty = true;
    }
    if canvas.model_mut().place_tiles(size) {
        canvas.edit();
    }
    if opening {
        canvas.prepare_reading(size);
    }
    if let Some(anchor) = canvas.reveal.take() {
        let path = &anchor.path;
        if !canvas.model().tiles.iter().any(|tile| &tile.path == path)
            && canvas
                .book
                .as_mut()
                .unwrap()
                .add_paths(&repo.0, [path.as_str()])
        {
            canvas.edit();
        }
        if let Some(index) = canvas
            .model()
            .tiles
            .iter()
            .position(|tile| &tile.path == path)
        {
            canvas.last_reveal = Some(anchor.clone());
            let content = canvas.contents.entry(path.clone()).or_default();
            #[cfg(target_arch = "wasm32")]
            content.refresh(&repo.0, &path);
            let row = content.row_at_anchor(anchor.line, anchor.before);
            content.expose(row);
            let viewport = wrap::anchor(content, row, anchor.line.map(|_| anchor.before));
            let file = repo
                .0
                .files
                .binary_search_by(|file| file.path.cmp(path))
                .ok()
                .map(|index| &repo.0.files[index]);
            let pending = content.pending() || !content.matches(file);
            canvas.pending_reveal = pending.then_some(anchor.clone());
            let tile = &mut canvas.model_mut().tiles[index];
            tile.viewport = viewport;
            tile.positioned = !pending;
            canvas.model_mut().place_tiles(size);
            let layout = canvas.layout(size);
            if opening {
                let rect = canvas.model().tiles[index].rect().unwrap();
                canvas.model_mut().pan = layout.pan_to(rect).to_array();
            }
            canvas.overview = false;
            canvas.reading.fitting = false;
            canvas.reading.tracking = Some(anchor.path.clone());
            canvas.focus = Some(anchor.path);
            canvas.edit();
        }
    }
    let dt = time.delta_secs();
    if canvas.save_pending {
        canvas.save_age += dt;
        if canvas.save_age >= 0.6 {
            canvas.save();
        }
    }
    let minimum = if canvas.shown_in_tablet { RAISE } else { 0. };
    if canvas.target {
        canvas.elapsed = (canvas.elapsed + dt).min(FULL);
    } else {
        canvas.elapsed = (canvas.elapsed - dt).max(minimum);
        if canvas.elapsed <= minimum {
            canvas.elapsed = 0.;
            canvas.dialog = Dialog::None;
            if let Some(root) = canvas.root.take() {
                commands.entity(root).despawn();
            }
            canvas.body = None;
            if let Some(camera) = canvas.camera.take() {
                commands.entity(camera).despawn();
            }
            browser_open(false);
        }
    }
}

fn path_dialog() -> Dialog {
    Dialog::Paths {
        query: String::new(),
        selected: HashSet::new(),
        offset: 0,
    }
}

fn browser_open(open: bool) {
    #[cfg(target_arch = "wasm32")]
    if let Some(document) = web_sys::window().and_then(|window| window.document())
        && let Some(canvas) = document.get_element_by_id("repo-city")
    {
        if open {
            document.exit_pointer_lock();
            let _ = canvas.set_attribute("data-diff-canvas", "");
        } else {
            let _ = canvas.remove_attribute("data-diff-canvas");
            let _ = canvas.remove_attribute("data-diff-canvas-files");
            let _ = canvas.remove_attribute("data-diff-canvas-status");
            let _ = canvas.remove_attribute("data-diff-canvas-layout");
            let _ = canvas.remove_attribute("data-diff-canvas-code");
            let _ = canvas.remove_attribute("data-diff-canvas-editor");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = open;
}

enum Gesture {
    Pan(Option<String>),
    Resize(String, model::Axis, f32),
    Select(Selection),
}

struct TouchDrag {
    id: u64,
    previous: Vec2,
    rows: f32,
    body: Option<String>,
    header: Option<String>,
}

fn header_at(canvas: &Canvas, layout: &view::Layout, point: Vec2) -> Option<String> {
    let tiles = &canvas.model().tiles;
    layout
        .tile_header_at(point, tiles, canvas.focus.as_deref())
        .map(|i| tiles[i].path.clone())
}

fn selection_at(
    canvas: &Canvas,
    layout: &view::Layout,
    repo: &Repository,
    point: Vec2,
) -> Option<Selection> {
    let index = layout.tile_body_at(point, &canvas.model().tiles, canvas.focus.as_deref())?;
    let tile = &canvas.model().tiles[index];
    let content = canvas.contents.get(&tile.path)?;
    let row = layout.row_at(point, &canvas.model().tiles, index);
    let (_, extent) = layout.rect(&canvas.model().tiles, index);
    let (_, wrap::Row::Code(line, _)) = wrap::code_rows(
        content,
        content.first_visible(tile),
        layout.code_width(extent),
    )
    .nth(row)?
    else {
        return None;
    };
    let file = tile.file(repo)?;
    if !content.matches(Some(file)) {
        return None;
    }
    let blob = if line.before {
        file.before.as_ref()?
    } else {
        file.after.as_ref()?
    };
    let line_number = line.line + 1;
    Some(Selection {
        anchor: review_notes::Anchor {
            path: tile.path.clone(),
            before: line.before,
            start: line_number,
            end: line_number,
        },
        blob: blob.id.clone(),
        section: line.section,
    })
}

fn input(
    mut canvas: ResMut<Canvas>,
    repo: Res<Repo>,
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    wheel: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut drag: Local<Option<(Gesture, Vec2)>>,
    (fields, mut review): (
        Query<&bevy::text::EditableText>,
        ResMut<review_notes::Review>,
    ),
    window: Query<(Entity, &Window, Option<&CursorIcon>), With<PrimaryWindow>>,
    mut commands: Commands,
    mut typing: MessageReader<KeyboardInput>,
    mut touches: MessageReader<bevy::input::touch::TouchInput>,
    mut touch_drag: Local<Option<TouchDrag>>,
    mut code_scroll: Local<interaction::CodeScroll>,
    #[cfg(not(target_arch = "wasm32"))] mut session: Option<ResMut<agent_session::Session>>,
    mut connections: Option<ResMut<connections::Connections>>,
) {
    let Ok((window_entity, window, current_icon)) = window.single() else {
        return;
    };
    if !canvas.target {
        typing.clear();
        touches.clear();
        *touch_drag = None;
        *drag = None;
        canvas.clear_divider_cursor(&mut commands, window_entity);
        return;
    }
    let size = Vec2::new(window.width(), window.height());
    if interaction::leave_pressed(&keys, !matches!(canvas.dialog, Dialog::None)) {
        apply(&mut canvas, &repo.0, size, Action::Close);
        canvas.shown_in_tablet = false;
        review.tablet_open = false;
        review.blocked = false;
        #[cfg(not(target_arch = "wasm32"))]
        commands.queue(|world: &mut World| {
            if let Some(mut tablet) = world.get_resource_mut::<review_tablet::Tablet>() {
                tablet.request_close();
            }
        });
        #[cfg(target_arch = "wasm32")]
        dismiss_browser_tablet();
        typing.clear();
        touches.clear();
        *drag = None;
        *touch_drag = None;
        canvas.clear_divider_cursor(&mut commands, window_entity);
        return;
    }
    let mut actions = std::mem::take(&mut canvas.actions);
    if buttons.just_pressed(MouseButton::Left) {
        canvas.tile_dragged = false;
    }
    if keys.just_pressed(KeyCode::Escape) {
        actions.push(match &canvas.dialog {
            Dialog::None => Action::Close,
            _ => Action::Cancel,
        });
    }
    if matches!(canvas.dialog, Dialog::New(_) | Dialog::Paths { .. }) {
        let target = match &mut canvas.dialog {
            Dialog::Paths { query, offset, .. } => {
                if keys.just_pressed(KeyCode::Backspace) {
                    *offset = 0;
                }
                query
            }
            _ => &mut canvas.name,
        };
        let mut typed = false;
        for event in typing.read() {
            if event.state != ButtonState::Pressed {
                continue;
            }
            if event.key_code == KeyCode::Backspace {
                typed |= target.pop().is_some();
            } else if let Some(text) = &event.text {
                for character in text.chars().filter(|character| !character.is_control()) {
                    if target.len() < 256 {
                        target.push(character);
                        typed = true;
                    }
                }
            }
        }
        if typed {
            if let Dialog::Paths { offset, .. } = &mut canvas.dialog {
                *offset = 0;
            }
            canvas.dirty = true;
        }
        if keys.just_pressed(KeyCode::Enter) {
            actions.push(if matches!(canvas.dialog, Dialog::New(_)) {
                Action::Create
            } else {
                Action::Add
            });
        }
    } else {
        typing.clear();
    }
    if matches!(canvas.dialog, Dialog::None) && canvas.elapsed >= FULL {
        let layout = canvas.layout(size);
        let cursor = window.cursor_position().unwrap_or(size / 2.);
        let index = layout.tile_at(cursor, &canvas.model().tiles, canvas.focus.as_deref());
        let divider = (!canvas.overview)
            .then(|| layout.divider_at(cursor, &canvas.model().tiles))
            .flatten();
        let resize_axis = match drag.as_ref() {
            Some((Gesture::Resize(_, axis, _), _)) => Some(*axis),
            _ => divider.map(|(_, axis)| axis),
        };
        if let Some(axis) = resize_axis {
            let icon = CursorIcon::from(match axis {
                model::Axis::Horizontal => SystemCursorIcon::EwResize,
                model::Axis::Vertical => SystemCursorIcon::NsResize,
            });
            if current_icon != Some(&icon) {
                commands.entity(window_entity).insert(icon);
            }
            canvas.divider_cursor = true;
        } else {
            canvas.clear_divider_cursor(&mut commands, window_entity);
        }
        let hovered = layout
            .tile_body_at(cursor, &canvas.model().tiles, canvas.focus.as_deref())
            .map(|index| canvas.model().tiles[index].path.clone());
        let control = keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]);
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        if buttons.just_pressed(MouseButton::Left) && cursor.y >= layout.top {
            let tiles = &canvas.model().tiles;
            let gesture = if let Some((index, axis)) = divider {
                let tile = &tiles[index];
                Some(Gesture::Resize(
                    tile.path.clone(),
                    axis,
                    tile.size[axis.along()],
                ))
            } else if let Some(path) = header_at(&canvas, &layout, cursor) {
                Some(Gesture::Pan(Some(path)))
            } else if hovered.is_some() {
                selection_at(&canvas, &layout, &repo.0, cursor).map(|selection| {
                    actions.push(Action::Select(selection.clone()));
                    Gesture::Select(selection)
                })
            } else if index.is_some_and(|index| {
                let (position, extent) = layout.rect(tiles, index);
                cursor.y - layout.top >= position.y + extent.y - layout.footer(extent)
            }) {
                None
            } else {
                Some(Gesture::Pan(None))
            };
            *drag = gesture.map(|gesture| (gesture, cursor));
        }
        if let Some((gesture, previous)) = drag.as_mut()
            && cursor != *previous
            && buttons.pressed(MouseButton::Left)
            && (!matches!(gesture, Gesture::Pan(_))
                || canvas.tile_dragged
                || cursor.distance_squared(*previous) >= 16.)
        {
            let delta = cursor - *previous;
            *previous = cursor;
            match gesture {
                Gesture::Pan(_) => {
                    canvas.tile_dragged = true;
                    actions.push(Action::Pan(-delta));
                }
                Gesture::Resize(path, axis, extent) => {
                    canvas.tile_dragged = true;
                    *extent += delta[axis.along()] / layout.zoom;
                    actions.push(Action::Resize(path.clone(), *axis, *extent));
                }
                Gesture::Select(origin) => {
                    if let Some(end) = selection_at(&canvas, &layout, &repo.0, cursor)
                        && origin.blob == end.blob
                        && origin.section == end.section
                        && let Some(anchor) = origin.anchor.extend(&end.anchor)
                    {
                        actions.push(Action::Select(Selection {
                            anchor,
                            blob: origin.blob.clone(),
                            section: origin.section,
                        }));
                    }
                }
            }
        }
        if !buttons.pressed(MouseButton::Left) {
            if buttons.just_released(MouseButton::Left)
                && !canvas.tile_dragged
                && let Some((Gesture::Pan(Some(path)), _)) = drag.take()
                && header_at(&canvas, &layout, cursor).as_ref() == Some(&path)
            {
                actions.push(Action::Tile(path));
            }
            *drag = None;
        }
        if !control {
            let held = |codes| f32::from(keys.any_pressed(codes));
            let movement = Vec2::new(
                held([KeyCode::KeyD, KeyCode::ArrowRight])
                    - held([KeyCode::KeyA, KeyCode::ArrowLeft]),
                held([KeyCode::KeyS, KeyCode::ArrowDown]) - held([KeyCode::KeyW, KeyCode::ArrowUp]),
            );
            if movement != Vec2::ZERO {
                actions.push(Action::Pan(movement.normalize() * time.delta_secs() * 850.));
            }
        }
        if wheel.delta != Vec2::ZERO && !control {
            let pixels = interaction::wheel_pixels(wheel.delta, wheel.unit);
            if shift {
                actions.push(Action::Pan(Vec2::new(-pixels.x - pixels.y, 0.)));
            } else if pixels.x.abs() > pixels.y.abs() {
                if hovered.is_none() {
                    actions.push(Action::Pan(Vec2::new(-pixels.x, 0.)));
                }
            } else if let Some(path) = hovered {
                let rows = code_scroll.take(&path, -pixels.y, layout.row_height());
                if rows != 0 {
                    actions.push(Action::Scroll(path, rows));
                }
            } else {
                actions.push(Action::Pan(Vec2::new(0., -pixels.y)));
            }
        }
        for event in touches.read() {
            use bevy::input::touch::TouchPhase;
            match event.phase {
                TouchPhase::Started if touch_drag.is_none() => {
                    canvas.tile_dragged = false;
                    *touch_drag = Some(TouchDrag {
                        id: event.id,
                        previous: event.position,
                        rows: 0.,
                        body: layout
                            .tile_body_at(
                                event.position,
                                &canvas.model().tiles,
                                canvas.focus.as_deref(),
                            )
                            .map(|index| canvas.model().tiles[index].path.clone()),
                        header: header_at(&canvas, &layout, event.position),
                    });
                }
                TouchPhase::Moved
                    if let Some(touch) = touch_drag.as_mut()
                        && touch.id == event.id =>
                {
                    let delta = touch.previous - event.position;
                    if canvas.tile_dragged || delta.length_squared() >= 16. {
                        touch.previous = event.position;
                        canvas.tile_dragged = true;
                        if let Some(path) = &touch.body {
                            touch.rows += delta.y / layout.row_height();
                            let rows = touch.rows.trunc();
                            touch.rows -= rows;
                            if rows != 0. {
                                actions.push(Action::Scroll(path.clone(), rows as isize));
                            }
                        } else {
                            actions.push(Action::Pan(delta));
                        }
                    }
                }
                TouchPhase::Ended | TouchPhase::Canceled
                    if touch_drag
                        .as_ref()
                        .is_some_and(|touch| touch.id == event.id) =>
                {
                    if let Some(touch) = touch_drag.take()
                        && event.phase == TouchPhase::Ended
                        && !canvas.tile_dragged
                        && let Some(path) = touch.header
                        && header_at(&canvas, &layout, event.position).as_ref() == Some(&path)
                    {
                        actions.push(Action::Tile(path));
                    }
                }
                _ => {}
            }
        }
        if let Some(path) = canvas.focus.as_ref() {
            for (key, rows) in [(KeyCode::PageDown, 15), (KeyCode::PageUp, -15)] {
                if keys.just_pressed(key) {
                    actions.push(Action::Scroll(path.clone(), rows));
                }
            }
            for (key, next) in [(KeyCode::BracketLeft, false), (KeyCode::BracketRight, true)] {
                if keys.just_pressed(key) {
                    actions.push(Action::Hunk(path.clone(), next));
                }
            }
        }
        let center = layout.viewport / 2.;
        if keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
            actions.push(Action::Zoom(1., center));
        }
        if keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
            actions.push(Action::Zoom(-1., center));
        }
        if control && keys.just_pressed(KeyCode::Digit0) {
            actions.push(Action::Overview);
        }
    } else {
        touches.clear();
        *touch_drag = None;
        *drag = None;
        canvas.clear_divider_cursor(&mut commands, window_entity);
    }
    for action in actions {
        if matches!(action, Action::ConnectionCity | Action::RemoveConnection(_)) {
            if let Some(connections) = connections.as_deref_mut() {
                match action {
                    Action::ConnectionCity => {
                        connections.show_city();
                        apply(&mut canvas, &repo.0, size, Action::Close);
                    }
                    Action::RemoveConnection(index) => {
                        if let Some(edge) = canvas.connection_edges.get(index) {
                            connections.set(vec![edge.clone()], false);
                        }
                        canvas.dialog = Dialog::None;
                        canvas.dirty = true;
                    }
                    _ => unreachable!(),
                }
            }
            continue;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(
            action,
            Action::Tile(..)
                | Action::Scroll(..)
                | Action::Hunk(..)
                | Action::ExpandContext(..)
                | Action::Pan(_)
                | Action::Zoom(..)
                | Action::Resize(..)
                | Action::Select(_)
                | Action::Overview
        ) && let Some(session) = session.as_deref_mut()
        {
            session.pause_following();
        }
        if matches!(
            action,
            Action::Comment | Action::EditLines | Action::SaveComment
        ) {
            annotate(&mut canvas, &repo.0, &mut review, &fields, action);
        } else {
            apply(&mut canvas, &repo.0, size, action);
        }
    }
}

fn apply(canvas: &mut Canvas, repo: &Repository, size: Vec2, action: Action) {
    #[cfg(target_arch = "wasm32")]
    if matches!(
        action,
        Action::Close
            | Action::Select(_)
            | Action::Choose
            | Action::Canvases
            | Action::Use(_)
            | Action::Overview
    ) {
        canvas.pending_edit = None;
    }
    if matches!(
        action,
        Action::Close
            | Action::Use(_)
            | Action::Create
            | Action::Tile(..)
            | Action::Scroll(..)
            | Action::Hunk(..)
    ) {
        canvas.pending_reveal = None;
    }
    canvas.dirty |= !matches!(action, Action::Pan(_));
    match action {
        Action::Comment
        | Action::EditLines
        | Action::SaveComment
        | Action::ConnectionCity
        | Action::RemoveConnection(_) => unreachable!(),
        Action::Connection(index) => {
            if let Some(edge) = canvas.connection_edges.get(index) {
                let anchor = SourceAnchor {
                    path: edge.to.path.clone(),
                    line: Some(edge.to.line),
                    before: edge.before,
                };
                canvas.reveal = Some(anchor);
            }
        }
        Action::Close => {
            canvas.target = false;
            if canvas.save_pending {
                canvas.save();
            }
        }
        Action::Canvases => canvas.dialog = Dialog::Canvases(None),
        Action::Choose => canvas.dialog = path_dialog(),
        Action::Cancel => {
            canvas.dialog = Dialog::None;
            if canvas.return_to_scene {
                canvas.target = false;
            }
        }
        Action::New => {
            let dialog = std::mem::take(&mut canvas.dialog);
            if let Dialog::Canvases(paths) = dialog {
                canvas.dialog = Dialog::New(paths.unwrap_or_default());
                canvas.name.clear();
                canvas.status.clear();
            }
        }
        Action::Use(index) => {
            let dialog = std::mem::take(&mut canvas.dialog);
            let book = canvas.book.as_mut().unwrap();
            book.select(index);
            if let Dialog::Canvases(Some(paths)) = dialog {
                book.add_paths(repo, paths.iter().map(String::as_str));
            }
            book.active_mut().place_tiles(size);
            canvas.focus = None;
            canvas.overview = false;
            canvas.reading = default();
            canvas.prepare_reading(size);
            canvas.selection = None;
            canvas.edit();
            if canvas.return_to_scene {
                canvas.target = false;
                canvas.save();
            }
        }
        Action::Create => {
            let Dialog::New(paths) = &canvas.dialog else {
                return;
            };
            let book = canvas.book.as_mut().unwrap();
            match book.create(&canvas.name) {
                Ok(()) => {
                    book.add_paths(repo, paths.iter().map(String::as_str));
                    book.active_mut().place_tiles(size);
                    canvas.dialog = Dialog::None;
                    canvas.focus = None;
                    canvas.overview = false;
                    canvas.reading = default();
                    canvas.prepare_reading(size);
                    canvas.selection = None;
                    canvas.status.clear();
                    canvas.edit();
                    if canvas.return_to_scene {
                        canvas.target = false;
                        canvas.save();
                    }
                }
                Err(error) => canvas.status = error,
            }
        }
        Action::SourcePage(direction) => {
            if let Dialog::Paths { offset, .. } = &mut canvas.dialog {
                *offset = offset.saturating_add_signed(direction);
            }
        }
        Action::Toggle(path) => {
            if let Dialog::Paths { selected, .. } = &mut canvas.dialog
                && !selected.remove(&path)
            {
                selected.insert(path);
            }
        }
        Action::Add => {
            if let Dialog::Paths { selected, .. } = &canvas.dialog
                && !selected.is_empty()
            {
                // Preserve repository order for selected paths.
                canvas.dialog = Dialog::Canvases(Some(
                    repo.files
                        .iter()
                        .filter(|file| selected.contains(&file.path))
                        .map(|file| file.path.clone())
                        .collect(),
                ));
            }
        }
        Action::Tile(path) => {
            canvas.reading.tracking = Some(path.clone());
            canvas.reading.fitting = false;
            if canvas.focus.as_ref() != Some(&path) {
                canvas.selection = None;
            }
            canvas.focus = Some(path);
        }
        Action::Select(selection) => {
            canvas.focus = Some(selection.anchor.path.clone());
            canvas.selection = Some(selection);
            canvas.status.clear();
        }
        Action::Hunk(path, next) => {
            if let Some(content) = canvas.contents.get(&path) {
                let current = canvas
                    .model()
                    .tiles
                    .iter()
                    .find(|tile| tile.path == path)
                    .filter(|tile| tile.positioned)
                    .map_or_else(|| content.row_at_line(None), |tile| tile.viewport.row);
                let row = content.hunk(current, next);
                if let Some(tile) = canvas
                    .model_mut()
                    .tiles
                    .iter_mut()
                    .find(|tile| tile.path == path)
                {
                    tile.viewport = model::Viewport::at(row);
                    tile.positioned = true;
                }
                canvas.focus = Some(path);
                canvas.edit();
            }
        }
        Action::ExpandContext(path, range) => {
            if let Some(content) = canvas.contents.get_mut(&path) {
                content.expand(range);
                canvas.focus = Some(path);
            }
        }
        Action::Scroll(path, delta) => {
            if let Some(content) = canvas.contents.get(&path)
                && let Some(index) = canvas
                    .model()
                    .tiles
                    .iter()
                    .position(|tile| tile.path == path)
            {
                let tiles = &canvas.model().tiles;
                let layout = canvas.layout(size);
                let (_, extent) = layout.rect(tiles, index);
                let start = content.first_visible(&tiles[index]);
                let next = wrap::scroll(content, start, layout.code_width(extent), delta);
                let tile = &mut canvas.model_mut().tiles[index];
                tile.viewport = next;
                tile.positioned = true;
                canvas.focus = Some(path);
                canvas.edit();
            }
        }
        Action::Resize(path, axis, extent) => {
            let pan = canvas.layout(size).pan;
            canvas.reading.stop_camera();
            canvas.model_mut().pan = pan.to_array();
            if canvas.model_mut().resize(&path, axis, extent) {
                canvas.edit();
            }
        }
        Action::Zoom(delta, center) => {
            let layout = canvas.layout(size);
            let zoom = (layout.zoom * 1.22_f32.powf(delta)).clamp(0.025, 2.5);
            let scale = |pan| view::Layout::clamp((pan + center) * (zoom / layout.zoom) - center);
            let mut pan = scale(layout.pan);
            let tiles = &canvas.model().tiles;
            if let Some(index) = tiles
                .iter()
                .position(|tile| Some(&tile.path) == canvas.focus.as_ref())
            {
                let (point, _) = layout.rect(tiles, index);
                if point.x >= 0. && point.x < layout.viewport.x && layout.visible(tiles, index) {
                    let rect = canvas.reading.rectangle(&tiles[index]);
                    let left = rect.origin.x * zoom - model::GAP;
                    let right = rect.end().x * zoom - layout.viewport.x + model::GAP;
                    pan.x = pan.x.clamp(right.min(left), left);
                }
            }
            canvas.reading.fitting = false;
            canvas.reading.stop_camera();
            let overview = canvas.overview;
            let model = canvas.model_mut();
            model.zoom = zoom;
            if overview {
                model.pan = scale(Vec2::from_array(model.pan)).to_array();
                canvas.reading.snap_to(pan);
            } else {
                model.pan = pan.to_array();
            }
            canvas.save_layout();
        }
        Action::Pan(delta) => {
            let pan = view::Layout::clamp(canvas.layout(size).pan + delta);
            canvas.reading.fitting = false;
            canvas.reading.stop_camera();
            if canvas.overview {
                canvas.reading.snap_to(pan);
            } else {
                canvas.model_mut().pan = pan.to_array();
                canvas.save_layout();
            }
            canvas.pan_dirty = true;
        }
        Action::Overview => {
            let layout = canvas.layout(size);
            canvas.reading.tracking = None;
            if canvas.overview {
                let home = canvas.model().pan.into();
                canvas.reading.fitting = false;
                canvas.reading.move_to(layout.pan, home);
            } else {
                canvas.model_mut().pan = layout.pan.to_array();
                canvas.reading.overview_scale = layout.zoom;
                canvas.reading.fitting = true;
            }
            canvas.overview = !canvas.overview;
        }
    }
}

fn annotate(
    canvas: &mut Canvas,
    repo: &Repository,
    review: &mut review_notes::Review,
    fields: &Query<&bevy::text::EditableText>,
    action: Action,
) {
    let result = (|| -> Result<(), String> {
        if matches!(action, Action::SaveComment) {
            let Dialog::Document(Document::Comment(selection, _)) = &canvas.dialog else {
                return Ok(());
            };
            selection.index(repo)?;
            let text = canvas
                .document_input
                .and_then(|input| fields.get(input).ok())
                .map(|field| field.value().to_string())
                .unwrap_or_default();
            review.save_comment(repo, selection.anchor.clone(), selection.blob.clone(), text)?;
            canvas.dialog = Dialog::None;
            return Ok(());
        }
        let Some(selection) = &canvas.selection else {
            return Ok(());
        };
        let document = if matches!(action, Action::Comment) {
            #[cfg(target_arch = "wasm32")]
            if !review.can_paint {
                return Err("Open a pull request and sign in to comment.".into());
            }
            let text = review
                .local_comment(repo, &selection.anchor)
                .map(|note| note.comment().to_owned())
                .unwrap_or_default();
            Document::Comment(selection.clone(), text)
        } else {
            let selection = selection.clone();
            start_edit(canvas, repo, &selection);
            return if canvas.status.is_empty() {
                Ok(())
            } else {
                Err(canvas.status.clone())
            };
        };
        canvas.dialog = Dialog::Document(document);
        Ok(())
    })();
    canvas.status = result.err().unwrap_or_default();
    canvas.dirty = true;
}

fn start_edit(canvas: &mut Canvas, repo: &Repository, selection: &Selection) {
    canvas.dirty = true;
    match Document::edit(repo, selection) {
        Ok(document) => {
            canvas.status.clear();
            canvas.dialog = Dialog::Document(document);
        }
        Err(error) => {
            #[cfg(target_arch = "wasm32")]
            if error.starts_with("Loading source from GitHub") {
                canvas.pending_edit = Some(selection.clone());
            }
            canvas.status = error;
        }
    }
}
