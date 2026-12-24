use bevy::{
    camera::visibility::RenderLayers,
    picking::{Pickable, events::PointerClick, pointer::PointerButton},
    text::LineBreak,
    ui::{UiTransform, Val2},
};

use super::{content::Rows, *};

pub(super) const TILE_HEADER: f32 = 38.;
pub(super) const TILE_FOOTER: f32 = 29.;
const CODE_INSET: f32 = 6.;

fn toolbar_height(width: f32) -> f32 {
    if width >= 1060. { 44. } else { 82. }
}
use model::GAP;
const CACHED_TILES: usize = 32;
const INK: Color = Color::srgb_u8(224, 235, 233);
const MUTED: Color = Color::srgb_u8(157, 185, 188);
const CHROME: Color = Color::srgb_u8(22, 42, 48);
const SURFACE: Color = Color::srgb_u8(13, 25, 30);
const CANVAS: Color = Color::srgb_u8(7, 16, 20);
const ACCENT: Color = Color::srgb_u8(117, 225, 205);
const ACTIVE: Color = Color::srgb_u8(23, 79, 87);

mod layout;
pub(super) use layout::{Layout, overview_field};

#[derive(Default)]
pub(super) struct RenderedTiles {
    surface: Option<Surface>,
    tiles: HashMap<String, Pane>,
    header: Option<Header>,
    dialog: bool,
    empty: Option<Entity>,
    links: Vec<(Entity, Vec2, Option<usize>)>,
    link_version: u64,
}

#[derive(Clone, Copy)]
struct Surface {
    body: Entity,
    board: Entity,
    header: Entity,
    overlay: Entity,
}

#[derive(PartialEq)]
struct Header {
    width: f32,
    name: String,
    overview: bool,
    has_selection: bool,
    status: String,
    voice: Option<&'static str>,
    connections: bool,
}

struct Pane {
    entity: Entity,
    drawn: PaneKey,
}

#[derive(Clone, PartialEq)]
struct PaneKey {
    rows: usize,
    code_width: usize,
    footer: bool,
    zoom: f32,
    content: u64,
    viewport: model::Viewport,
    positioned: bool,
    focus: bool,
    selection: Option<review_notes::Anchor>,
    change: Option<Change>,
}

impl PaneKey {
    fn can_reuse(&self, next: &Self, moving: bool) -> bool {
        self == next
            || (moving
                && self.content == next.content
                && self.viewport == next.viewport
                && self.positioned == next.positioned
                && self.focus == next.focus
                && self.selection == next.selection
                && self.change == next.change)
    }
}

pub(super) fn render(
    mut commands: Commands,
    mut canvas: ResMut<Canvas>,
    time: Res<Time>,
    windows: Query<&Window, With<PrimaryWindow>>,
    pose: Query<&Transform, With<android::ViewTablet>>,
    mut nodes: Query<&mut Node>,
    mut transforms: Query<&mut UiTransform>,
    repo: Res<Repo>,
    mut rendered: Local<RenderedTiles>,
    #[cfg(not(target_arch = "wasm32"))] mut worker: Local<content::Worker>,
    #[cfg(not(target_arch = "wasm32"))] session: Option<Res<agent_session::Session>>,
    links: Option<Res<file_links::Links>>,
) {
    if !canvas.is_open() || canvas.elapsed < RAISE || canvas.book.is_none() {
        if let Some(root) = canvas.root
            && let Ok(mut node) = nodes.get_mut(root)
        {
            node.display = Display::None;
        }
        return;
    }
    let Ok(window) = windows.single() else { return };
    let size = Vec2::new(window.width(), window.height());
    let t = ((canvas.elapsed - RAISE) / EXPAND).clamp(0., 1.);
    let t = t * t * (3. - 2. * t);
    let mut bounds = (Vec2::ZERO, size);
    if t < 1.
        && let Ok(pose) = pose.single()
        && let Some(corners) = android::tablet_corners(pose, size)
    {
        let min = Vec2::new(corners[0], corners[1]);
        let max = Vec2::new(corners[4], corners[5]);
        bounds = (min.lerp(Vec2::ZERO, t), max.lerp(size, t));
    }
    let extent = (bounds.1 - bounds.0).max(Vec2::ONE);
    let show_document = matches!(canvas.dialog, Dialog::Document(_));
    if canvas.document_rendered && show_document {
        if let Some(feedback) = canvas.document_feedback {
            let value = canvas.status.clone();
            commands.queue(move |world: &mut World| {
                if let Some(mut text) = world.get_mut::<Text>(feedback)
                    && text.0 != value
                {
                    text.0 = value;
                }
            });
        }
        return;
    }
    canvas.document_rendered = show_document;
    canvas.document_input = None;
    canvas.document_feedback = None;
    let mut redraw = canvas.dirty;
    if redraw
        || links
            .as_deref()
            .is_some_and(|links| links.version() != rendered.link_version)
    {
        rendered.link_version = links.as_deref().map_or(0, file_links::Links::version);
        let related = links
            .as_deref()
            .and_then(file_links::Links::file)
            .filter(|file| canvas.reading_path() == Some(file.path.as_str()))
            .map(|file| {
                let mut paths = Vec::new();
                for target in file
                    .links
                    .iter()
                    .filter_map(|link| link.destination.as_ref())
                {
                    if target.path != file.path
                        && !paths.contains(&target.path)
                        && canvas
                            .model()
                            .tiles
                            .iter()
                            .any(|tile| tile.path == target.path)
                    {
                        paths.push(target.path.clone());
                        if paths.len() == 4 {
                            break;
                        }
                    }
                }
                paths
            })
            .unwrap_or_default();
        if canvas.related != related {
            canvas.related = related;
            redraw = true;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some((scope, batch)) = worker.take() {
        redraw = true;
        if canvas
            .book
            .as_ref()
            .is_some_and(|book| book.scope() == &scope)
        {
            for (path, content) in batch {
                let file = repo
                    .0
                    .files
                    .binary_search_by(|file| file.path.cmp(&path))
                    .ok()
                    .map(|index| &repo.0.files[index]);
                if content.matches(file) {
                    canvas.contents.insert(path, content);
                }
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let voice = session
        .as_deref()
        .and_then(agent_session::Session::canvas_voice_label);
    #[cfg(target_arch = "wasm32")]
    let voice = None;
    redraw |= rendered.header.as_ref().and_then(|header| header.voice) != voice;
    let (root, body) = match (canvas.root, canvas.body) {
        (Some(root), Some(body)) => (root, body),
        _ => {
            let camera = commands
                .spawn((
                    Camera2d,
                    Camera {
                        order: 3,
                        clear_color: ClearColorConfig::None,
                        ..default()
                    },
                    RenderLayers::none(),
                ))
                .id();
            canvas.camera = Some(camera);
            let root = commands
                .spawn((
                    UiTargetCamera(camera),
                    GlobalZIndex(1_100),
                    Node {
                        position_type: PositionType::Absolute,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(CANVAS),
                ))
                .id();
            let body = commands
                .spawn((
                    ChildOf(root),
                    Node {
                        width: px(size.x),
                        height: px(size.y),
                        flex_shrink: 0.,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .id();
            canvas.root = Some(root);
            canvas.body = Some(body);
            redraw = true;
            (root, body)
        }
    };
    let update_bounds = move |node: &mut Node| {
        node.display = Display::Flex;
        node.left = px(bounds.0.x);
        node.top = px(bounds.0.y);
        node.width = px(extent.x);
        node.height = px(extent.y);
    };
    if let Ok(mut node) = nodes.get_mut(root) {
        if node.display != Display::Flex
            || node.left != px(bounds.0.x)
            || node.top != px(bounds.0.y)
            || node.width != px(extent.x)
            || node.height != px(extent.y)
        {
            update_bounds(&mut node);
        }
    } else {
        commands.queue(move |world: &mut World| {
            if let Some(mut node) = world.get_mut::<Node>(root) {
                update_bounds(&mut node);
            }
        });
    }
    let moved = canvas.advance_presentation(size, time.delta_secs(), redraw);
    let pan_dirty = std::mem::take(&mut canvas.pan_dirty) || moved;
    if !redraw && !pan_dirty {
        return;
    }
    if let Ok(mut node) = nodes.get_mut(body)
        && (node.width != px(size.x) || node.height != px(size.y))
    {
        node.width = px(size.x);
        node.height = px(size.y);
    }
    canvas.dirty = false;
    let layout = canvas.layout(size);
    let visible = canvas
        .model()
        .tiles
        .iter()
        .enumerate()
        .filter(|(index, _)| layout.visible(&canvas.model().tiles, *index))
        .map(|(index, tile)| (index, tile.path.clone()))
        .collect::<Vec<_>>();
    if canvas.contents.len() > CACHED_TILES {
        let visible_paths = visible
            .iter()
            .map(|(_, path)| path.as_str())
            .collect::<HashSet<_>>();
        let focus = canvas.focus.clone();
        canvas.contents.retain(|path, content| {
            visible_paths.contains(path.as_str())
                || focus.as_ref() == Some(path)
                || content.metadata_only()
        });
    }
    let previews: Vec<_> = visible
        .iter()
        .filter(|(index, path)| {
            let (_, extent) = layout.rect(&canvas.model().tiles, *index);
            !layout.compact(extent) || canvas.focus.as_ref() == Some(path)
        })
        .cloned()
        .collect();
    #[cfg(not(target_arch = "wasm32"))]
    worker.schedule(&canvas, &repo.0, &previews);
    #[cfg(target_arch = "wasm32")]
    for (_, path) in &previews {
        let content = canvas.contents.entry(path.clone()).or_default();
        let was_metadata = content.metadata_only();
        content.refresh(&repo.0, path);
        if was_metadata != content.metadata_only() {
            canvas.dirty = true;
        }
    }
    if let Some(anchor) = canvas.pending_reveal.as_ref()
        && let Some(content) = canvas.contents.get(&anchor.path)
        && !content.pending()
        && canvas
            .model()
            .tiles
            .iter()
            .find(|tile| tile.path == anchor.path)
            .is_some_and(|tile| content.matches(tile.file(&repo.0)))
    {
        let row = content.row_at_anchor(anchor.line, anchor.before);
        let anchor = canvas.pending_reveal.take().unwrap();
        let content = canvas.contents.get_mut(&anchor.path).unwrap();
        content.expose(row);
        let viewport = wrap::anchor(content, row, anchor.line.map(|_| anchor.before));
        if let Some(tile) = canvas
            .model_mut()
            .tiles
            .iter_mut()
            .find(|tile| tile.path == anchor.path)
        {
            tile.viewport = viewport;
            tile.positioned = true;
            canvas.edit();
            canvas.dirty = false;
        }
    }
    let surface = if let Some(surface) = rendered.surface.filter(|surface| surface.body == body) {
        surface
    } else {
        let header = commands.spawn((ChildOf(body), Node::default())).id();
        let board = commands
            .spawn((
                ChildOf(body),
                Node {
                    width: percent(100.),
                    height: px(layout.viewport.y),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ))
            .id();
        let overlay = commands
            .spawn((
                ChildOf(body),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        let surface = Surface {
            body,
            header,
            board,
            overlay,
        };
        *rendered = RenderedTiles {
            surface: Some(surface),
            ..default()
        };
        surface
    };
    if let Ok(mut board) = nodes.get_mut(surface.board)
        && board.height != px(layout.viewport.y)
    {
        board.height = px(layout.viewport.y);
    }
    if redraw || rendered.header.is_none() {
        let header = Header {
            width: size.x,
            name: canvas.model().name.clone(),
            overview: canvas.overview,
            has_selection: canvas.selection.is_some(),
            status: canvas.status.clone(),
            voice,
            connections: canvas.connection_mode,
        };
        if rendered.header.as_ref() != Some(&header) {
            commands
                .entity(surface.header)
                .despawn_children()
                .with_children(|parent| {
                    toolbar(parent, &canvas, &layout, header.voice);
                });
            rendered.header = Some(header);
        }
    }
    let has_dialog = !matches!(canvas.dialog, Dialog::None);
    if (redraw && has_dialog) || rendered.dialog != has_dialog {
        commands
            .entity(surface.overlay)
            .despawn_children()
            .with_children(|parent| {
                if let Dialog::Document(document) = &canvas.dialog {
                    let (field, feedback) = document_panel(parent, document, &repo.0, size);
                    canvas.document_input = field;
                    canvas.document_feedback = feedback;
                } else if has_dialog {
                    dialog(parent, &canvas, &repo.0, size);
                }
            });
        rendered.dialog = has_dialog;
    }
    if canvas.model().tiles.is_empty() && rendered.empty.is_none() {
        let empty = commands
            .spawn((
                ChildOf(surface.board),
                label(
                    if canvas.connection_mode {
                        "Save a connection from a road or an import."
                    } else {
                        "No files on this canvas"
                    },
                    15.,
                    MUTED,
                ),
                Node {
                    margin: UiRect::all(px(18.)),
                    ..default()
                },
            ))
            .id();
        rendered.empty = Some(empty);
    } else if !canvas.model().tiles.is_empty()
        && let Some(empty) = rendered.empty.take()
    {
        commands.entity(empty).despawn();
    }
    sync_links(
        &mut commands,
        &mut transforms,
        surface.board,
        &mut rendered.links,
        &layout,
        &canvas,
    );
    sync_panes(
        &mut commands,
        &mut nodes,
        &mut transforms,
        &mut rendered.tiles,
        surface.board,
        &canvas,
        &layout,
        &repo.0,
        &visible,
    );
    #[cfg(target_arch = "wasm32")]
    if geometry::inspection_enabled() {
        publish_view(&canvas, &layout);
    }
}

fn sync_panes(
    commands: &mut Commands,
    nodes: &mut Query<&mut Node>,
    transforms: &mut Query<&mut UiTransform>,
    panes: &mut HashMap<String, Pane>,
    board: Entity,
    canvas: &Canvas,
    layout: &Layout,
    repo: &Repository,
    visible: &[(usize, String)],
) {
    let visible_paths: HashSet<_> = visible.iter().map(|(_, path)| path.as_str()).collect();
    panes.retain(|path, pane| {
        let keep = visible_paths.contains(path.as_str());
        if !keep {
            commands.entity(pane.entity).despawn();
        }
        keep
    });
    commands.entity(board).with_children(|parent| {
        for (index, path) in visible {
            let tile = &canvas.model().tiles[*index];
            let file = tile.file(repo);
            let content = canvas
                .contents
                .get(path)
                .filter(|content| content.matches(file));
            let (point, extent) = layout.rect(&canvas.model().tiles, *index);
            let change = file.map(|file| &file.change);
            let drawn = PaneKey {
                rows: if layout.compact(extent) {
                    0
                } else {
                    layout.rows(extent)
                },
                code_width: layout.code_width(extent),
                footer: layout.footer(extent) > 0.,
                zoom: layout.zoom,
                content: content.map_or(0, |content| content.revision),
                viewport: tile.viewport,
                positioned: tile.positioned,
                focus: canvas.focus.as_ref() == Some(path),
                selection: canvas
                    .selection
                    .as_ref()
                    .filter(|selection| selection.anchor.path == *path)
                    .map(|s| s.anchor.clone()),
                change: change.cloned(),
            };
            if let Some(existing) = panes.get(path) {
                if existing.drawn.can_reuse(&drawn, canvas.reading.moving()) {
                    if let Ok(mut node) = nodes.get_mut(existing.entity)
                        && (node.width != px(extent.x) || node.height != px(extent.y))
                    {
                        node.width = px(extent.x);
                        node.height = px(extent.y);
                    }
                    if let Ok(mut transform) = transforms.get_mut(existing.entity) {
                        let translation = Val2::new(px(point.x), px(point.y));
                        if transform.translation != translation {
                            transform.translation = translation;
                        }
                    }
                    continue;
                }
                parent.commands().entity(existing.entity).despawn();
            }
            let entity = panel(parent, canvas, layout, *index, tile, content, change);
            panes.insert(path.clone(), Pane { entity, drawn });
        }
    });
}

fn sync_links(
    commands: &mut Commands,
    transforms: &mut Query<&mut UiTransform>,
    board: Entity,
    entities: &mut Vec<(Entity, Vec2, Option<usize>)>,
    layout: &Layout,
    canvas: &Canvas,
) {
    use bevy::math::Rot2;
    let tiles = &canvas.model().tiles;
    let index_of = |path: &str| tiles.iter().position(|tile| tile.path == path);
    let mut segments = Vec::new();
    if canvas.connection_mode {
        for (index, edge) in canvas.connection_edges.iter().enumerate() {
            if let Some((center, width, angle)) = index_of(&edge.from.path)
                .zip(index_of(&edge.to.path))
                .and_then(|(from, to)| layout.link(tiles, from, to))
            {
                segments.push((center, width, angle, Some(index)));
                let along = Vec2::from_angle(angle);
                let tip = center + along * (width * 0.5 - 1.);
                for turn in [-0.52, 0.52] {
                    let wing = Vec2::from_angle(angle + turn);
                    segments.push((tip - wing * 4., 8., angle + turn, Some(index)));
                }
            }
        }
    } else if let Some(from) = canvas.reading_path().and_then(index_of) {
        segments.extend(canvas.related.iter().filter_map(|path| {
            let (center, width, angle) = layout.link(tiles, from, index_of(path)?)?;
            Some((center, width, angle, None))
        }));
    }
    let mut count = 0;
    for (index, (center, width, angle, action)) in segments.into_iter().enumerate() {
        let extent = Vec2::new(width, if action.is_some() { 14. } else { 2. });
        let point = center - extent / 2.;
        let rotation = Rot2::radians(angle);
        count += 1;
        let translation = Val2::new(px(point.x), px(point.y));
        if let Some((entity, size, previous)) = entities.get_mut(index) {
            if let Ok(mut transform) = transforms.get_mut(*entity)
                && (transform.translation != translation || transform.rotation != rotation)
            {
                transform.translation = translation;
                transform.rotation = rotation;
            }
            if *size != extent {
                commands.entity(*entity).insert(Node {
                    position_type: PositionType::Absolute,
                    width: px(extent.x),
                    height: px(extent.y),
                    ..default()
                });
                *size = extent;
            }
            if *previous != action {
                if let Some(index) = action {
                    commands
                        .entity(*entity)
                        .insert((Action::Connection(index), Pickable::default()));
                } else {
                    commands
                        .entity(*entity)
                        .remove::<Action>()
                        .insert(Pickable::IGNORE);
                }
                *previous = action;
            }
        } else {
            let mut entity = commands.spawn((
                ChildOf(board),
                Node {
                    position_type: PositionType::Absolute,
                    width: px(extent.x),
                    height: px(extent.y),
                    ..default()
                },
                UiTransform {
                    rotation,
                    ..UiTransform::from_xy(px(point.x), px(point.y))
                },
                ZIndex(-1),
            ));
            entity.observe(clicked);
            entity.with_child((
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: px(2.),
                    top: px(if action.is_some() { 6. } else { 0. }),
                    ..default()
                },
                Pickable::IGNORE,
                BackgroundColor(ACCENT.with_alpha(0.75)),
            ));
            if let Some(index) = action {
                entity.insert(Action::Connection(index));
            } else {
                entity.insert(Pickable::IGNORE);
            }
            entities.push((entity.id(), extent, action));
        }
    }
    for (entity, _, _) in entities.drain(count..) {
        commands.entity(entity).despawn();
    }
}

#[cfg(target_arch = "wasm32")]
fn publish_view(canvas: &Canvas, layout: &Layout) {
    if let Some(document) = web_sys::window().and_then(|window| window.document())
        && let Some(element) = document.get_element_by_id("repo-city")
    {
        let paths = canvas
            .model()
            .tiles
            .iter()
            .map(|tile| tile.path.as_str())
            .collect::<Vec<_>>();
        let _ = element.set_attribute("data-diff-canvas", &paths.join("\n"));
        let _ = element.set_attribute(
            "data-diff-canvas-files",
            &serde_json::to_string(&paths).unwrap_or_default(),
        );
        let _ = element.set_attribute("data-diff-canvas-status", &canvas.status);
        let _ = element.toggle_attribute_with_force(
            "data-diff-canvas-editor",
            matches!(canvas.dialog, Dialog::Document(_)),
        );
        let _ = element.set_attribute(
            "data-diff-canvas-layout",
            &serde_json::json!({
                "pan": layout.pan.to_array(),
                "zoom": layout.zoom,
                "overview": canvas.overview,
                "moving": canvas.reading.moving(),
                "textZoom": layout.zoom,
                "focus": canvas.focus,
                "metadataOnly": paths.iter().filter(|path| canvas.metadata_only(path)).collect::<Vec<_>>(),
                "viewport": layout.viewport.to_array(),
                "tiles": (0..paths.len()).map(|index| {
                    let (point, extent) = layout.rect(&canvas.model().tiles, index);
                    [point.x, point.y + layout.top, extent.x, extent.y]
                }).collect::<Vec<_>>(),
            })
            .to_string(),
        );
    }
}

fn label(text: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font: bevy::text::FontSource::list([Handle::<Font>::default(), MATH_FONT, EMOJI_FONT]),
            ..TextFont::from_font_size(size)
        },
        TextColor(color),
        TextLayout::linebreak(LineBreak::NoWrap),
        Pickable::IGNORE,
    )
}

fn container(direction: FlexDirection, gap: f32) -> Node {
    Node {
        flex_direction: direction,
        column_gap: px(gap),
        row_gap: px(gap),
        align_items: if direction == FlexDirection::Row {
            AlignItems::Center
        } else {
            AlignItems::Stretch
        },
        ..default()
    }
}

fn button(parent: &mut ChildSpawnerCommands, text: impl Into<String>, action: Action) {
    parent
        .spawn((
            bevy::ui_widgets::Button,
            Node {
                min_height: px(28.),
                padding: UiRect::axes(px(7.), px(3.)),
                ..default()
            },
            BackgroundColor(CHROME),
            action,
        ))
        .observe(clicked)
        .with_child(label(text, 13., INK));
}

fn clicked(mut event: On<PointerClick>, actions: Query<&Action>, mut canvas: ResMut<Canvas>) {
    if canvas.target
        && canvas.elapsed >= FULL
        && let Ok(action) = actions.get(event.entity)
    {
        match (event.button, action) {
            (PointerButton::Primary, action) => {
                event.propagate(false);
                canvas.actions.push(action.clone());
            }
            (PointerButton::Secondary, Action::Connection(index)) => {
                event.propagate(false);
                canvas.dialog = Dialog::Connection(*index);
                canvas.dirty = true;
            }
            _ => {}
        }
    }
}

fn toolbar(
    parent: &mut ChildSpawnerCommands,
    canvas: &Canvas,
    layout: &Layout,
    voice: Option<&str>,
) {
    let wide = layout.viewport.x >= 1060.;
    let direction = if wide {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };
    parent
        .spawn((
            Node {
                width: percent(100.),
                height: px(layout.top),
                flex_shrink: 0.,
                padding: UiRect::axes(px(GAP), px(7.)),
                overflow: Overflow::clip(),
                ..container(direction, 5.)
            },
            BackgroundColor(CHROME),
        ))
        .with_children(|parent| {
            parent
                .spawn(container(FlexDirection::Row, 6.))
                .with_children(|row| {
                    if canvas.connection_mode {
                        tab(row, "‹ Connections", Action::Close, false, 132.);
                        tab(row, "Canvas", Action::Overview, true, 84.);
                        tab(row, "City", Action::ConnectionCity, false, 64.);
                        return;
                    }
                    tab(row, "‹ Files", Action::Close, false, 78.);
                    tab(
                        row,
                        &format!("{} ▾", canvas.model().name),
                        Action::Canvases,
                        true,
                        (layout.viewport.x - 205.).clamp(64., 210.),
                    );
                    tab(row, "+ Add files", Action::Choose, false, 110.);
                });
            parent
                .spawn(container(FlexDirection::Row, 5.))
                .with_children(|row| {
                    tab(
                        row,
                        if canvas.overview {
                            "Reading view"
                        } else {
                            "Show all"
                        },
                        Action::Overview,
                        canvas.overview,
                        124.,
                    );
                    if canvas.selection.is_some() {
                        tab(row, "Comment", Action::Comment, false, 92.);
                        tab(row, "Edit lines", Action::EditLines, false, 104.);
                    }
                    if !canvas.status.is_empty() {
                        row.spawn(label(canvas.status.clone(), 12., MUTED));
                    }
                });
            if let Some(voice) = voice {
                parent
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            right: px(GAP),
                            top: px(if wide { 13. } else { 51. }),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_child(label(voice, 12., ACCENT));
            }
        });
}

fn tab(
    parent: &mut ChildSpawnerCommands,
    text: &str,
    action: Action,
    active: bool,
    max_width: f32,
) {
    parent
        .spawn((
            bevy::ui_widgets::Button,
            Node {
                min_height: px(28.),
                max_width: px(max_width),
                padding: UiRect::axes(px(8.), px(4.)),
                border: UiRect::bottom(px(1.)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(if active { ACTIVE } else { Color::NONE }),
            BorderColor::all(if active { ACCENT } else { Color::NONE }),
            action,
        ))
        .observe(clicked)
        .with_child(label(text, 13., if active { INK } else { MUTED }));
}

fn panel(
    parent: &mut ChildSpawnerCommands,
    canvas: &Canvas,
    layout: &Layout,
    index: usize,
    tile: &model::Tile,
    content: Option<&Content>,
    change: Option<&Change>,
) -> Entity {
    let (point, extent) = layout.rect(&canvas.model().tiles, index);
    let zoom = layout.zoom;
    let selected = canvas.focus.as_deref() == Some(tile.path.as_str());
    let (folder, name) = tile.path.rsplit_once('/').unwrap_or(("", &tile.path));
    let empty = Content::default();
    let content = content.unwrap_or(&empty);
    let top = content.first_visible(tile);
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: px(extent.x),
                height: px(extent.y),
                overflow: Overflow::clip(),
                border: UiRect::all(px(1.)),
                ..container(FlexDirection::Column, 0.)
            },
            UiTransform::from_xy(px(point.x), px(point.y)),
            BorderColor::all(if selected { ACCENT } else { CHROME }),
            BackgroundColor(SURFACE),
            ZIndex(i32::from(selected)),
        ))
        .with_children(|parent| {
            let mode = match &content.rows {
                Rows::Diff(diff) if diff.final_newline_changed => {
                    "Changes · final newline changed".into()
                }
                Rows::Diff(_) => "Changes".into(),
                Rows::Error(message) if content.metadata_only() => message.clone(),
                _ => "Source".into(),
            };
            parent
                .spawn((
                    Node {
                        width: percent(100.),
                        height: px(TILE_HEADER),
                        flex_shrink: 0.,
                        padding: UiRect::axes(px(8.), px(3.)),
                        overflow: Overflow::clip(),
                        ..container(FlexDirection::Column, 0.)
                    },
                    BackgroundColor(if selected { ACTIVE } else { CHROME }),
                ))
                .with_children(|parent| {
                    parent.spawn(label(name, 14., INK));
                    let detail = if folder.is_empty() {
                        mode
                    } else {
                        format!("{mode} · {folder}")
                    };
                    parent.spawn(label(detail, 11., MUTED));
                });
            parent
                .spawn(Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    min_height: px(0.),
                    overflow: Overflow::clip(),
                    ..container(FlexDirection::Column, 0.)
                })
                .with_children(|parent| {
                    if content.metadata_only() || layout.compact(extent) {
                        return;
                    }
                    let mut lines = wrap::code_rows(content, top, layout.code_width(extent))
                        .take(layout.rows(extent))
                        .peekable();
                    if lines.peek().is_none() {
                        let status = match &content.rows {
                            Rows::Diff(_) => "No text changes",
                            Rows::Source(_) => "Empty source",
                            Rows::Error(error) => error,
                            Rows::Missing if change.is_none() => {
                                "File unavailable in this snapshot"
                            }
                            Rows::Missing => "Loading source…",
                        };
                        parent.spawn(label(status, 13., MUTED));
                    }
                    for (_, display) in lines {
                        let (line, bytes) = match display {
                            wrap::Row::Code(line, bytes) => (line, bytes),
                            wrap::Row::Gap(range) => {
                                context_button(parent, &tile.path, range, zoom);
                                continue;
                            }
                        };
                        let selected = canvas.selection.as_ref().is_some_and(|selection| {
                            let anchor = &selection.anchor;
                            anchor.path == tile.path
                                && anchor.before == line.before
                                && (anchor.start..=anchor.end).contains(&(line.line + 1))
                        });
                        row(parent, line, bytes, zoom, selected);
                    }
                });
            if layout.footer(extent) > 0. {
                parent
                    .spawn(Node {
                        height: px(TILE_FOOTER),
                        flex_shrink: 0.,
                        overflow: Overflow::clip(),
                        ..container(FlexDirection::Row, 2.)
                    })
                    .with_children(|parent| {
                        if matches!(&content.rows, Rows::Diff(diff) if diff.hunks.len() > 1) {
                            button(parent, "‹ hunk", Action::Hunk(tile.path.clone(), false));
                            button(parent, "hunk ›", Action::Hunk(tile.path.clone(), true));
                        }
                    });
            }
        })
        .id()
}

fn context_button(
    parent: &mut ChildSpawnerCommands,
    path: &str,
    range: std::ops::Range<usize>,
    zoom: f32,
) {
    let caption = format!("Show {} unchanged lines", range.len());
    parent
        .spawn((
            bevy::ui_widgets::Button,
            Node {
                width: percent(100.),
                height: px(17. * zoom),
                min_height: px(17. * zoom),
                padding: UiRect::horizontal(px(6.)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(SURFACE),
            Action::ExpandContext(path.into(), range),
        ))
        .observe(clicked)
        .with_child(label(caption, 12. * zoom, MUTED));
}

fn row(
    parent: &mut ChildSpawnerCommands,
    line: content::Line<'_>,
    bytes: std::ops::Range<usize>,
    zoom: f32,
    selected: bool,
) {
    let (background, ink) = match line.mark {
        '+' => (Color::srgb(0.08, 0.20, 0.16), Color::srgb(0.72, 0.94, 0.80)),
        '-' => (Color::srgb(0.24, 0.10, 0.15), Color::srgb(1., 0.78, 0.83)),
        _ => (SURFACE, INK),
    };
    let background = if selected {
        Color::srgb_u8(35, 71, 69)
    } else {
        background
    };
    let number = line.line + 1;
    let first = bytes.start == 0;
    let text = line.text[bytes].replace('\t', "    ");
    let text = if first {
        format!("{number:>5} {}  {text}", line.mark)
    } else {
        format!("{:width$}{text}", "", width = wrap::prefix_columns(number))
    };
    parent
        .spawn((
            Node {
                width: percent(100.),
                height: px(17. * zoom),
                min_height: px(17. * zoom),
                padding: UiRect::horizontal(px(CODE_INSET * zoom)),
                overflow: Overflow::clip(),
                ..default()
            },
            Pickable::IGNORE,
            BackgroundColor(background),
        ))
        .with_children(|row| {
            let glyphs = label(text, wrap::FONT_SIZE * zoom, ink);
            #[cfg(target_arch = "wasm32")]
            let glyphs = (glyphs, geometry::CodeFragment);
            row.spawn(glyphs);
        });
}

fn document_panel(
    parent: &mut ChildSpawnerCommands,
    document: &Document,
    repo: &Repository,
    size: Vec2,
) -> (Option<Entity>, Option<Entity>) {
    use bevy::input_focus::{FocusCause, InputFocus};
    let mut field = None;
    let mut feedback = None;
    let mut modal = parent.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.),
            height: percent(100.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(CANVAS.with_alpha(0.77)),
        GlobalZIndex(1_150),
    ));
    #[cfg(target_arch = "wasm32")]
    modal.insert(geometry::DialogControls);
    modal.with_children(|overlay| {
        overlay
            .spawn((
                Node {
                    width: px((size.x - 24.).min(1050.)),
                    height: px(if matches!(document, Document::Edit(..)) {
                        (size.y - 32.).min(650.)
                    } else {
                        (size.y - 24.).min(250.)
                    }),
                    padding: UiRect::all(px(14.)),
                    ..container(FlexDirection::Column, 8.)
                },
                BackgroundColor(SURFACE),
            ))
            .with_children(|panel| match document {
                Document::Comment(selection, text) => {
                    panel.spawn(label(
                        format!(
                            "{} · lines {}–{}",
                            selection.anchor.path, selection.anchor.start, selection.anchor.end
                        ),
                        15.,
                        INK,
                    ));
                    field = Some(native_panel::input(panel, "Comment", text, 0, true));
                    feedback = Some(panel.spawn(label("", 13., MUTED)).id());
                    panel
                        .spawn(container(FlexDirection::Row, 6.))
                        .with_children(|bar| {
                            button(bar, "Save comment", Action::SaveComment);
                            button(bar, "Cancel", Action::Cancel);
                        });
                }
                Document::Edit(identity, source) => {
                    panel
                        .spawn(container(FlexDirection::Row, 8.))
                        .with_children(|bar| {
                            button(bar, "Done", Action::Cancel);
                            bar.spawn(label(
                                format!(
                                    "{} · lines {}–{}",
                                    identity.path,
                                    identity.range.start + 1,
                                    identity.range.end
                                ),
                                15.,
                                INK,
                            ));
                        });
                    #[cfg(not(target_arch = "wasm32"))]
                    let apply = (repo.is_worktree() && !identity.before).then(|| {
                        source_editor::ApplyTarget {
                            root: repo.root.clone(),
                            path: identity.path.clone(),
                            expected: source.clone(),
                            bytes: 0..0,
                        }
                    });
                    #[cfg(target_arch = "wasm32")]
                    let apply = {
                        let _ = repo;
                        None
                    };
                    field = Some(source_editor::spawn(panel, identity.clone(), source, apply));
                }
            });
    });
    if let Some(field) = field {
        parent.commands().queue(move |world: &mut World| {
            world
                .resource_mut::<InputFocus>()
                .set(field, FocusCause::Pressed);
        });
    }
    (field, feedback)
}

fn dialog(parent: &mut ChildSpawnerCommands, canvas: &Canvas, repo: &Repository, size: Vec2) {
    let mut modal = parent.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(0.),
            top: px(0.),
            width: percent(100.),
            height: percent(100.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(Color::srgba(0.015, 0.025, 0.04, 0.75)),
        Pickable::default(),
    ));
    #[cfg(target_arch = "wasm32")]
    modal.insert(geometry::DialogControls);
    modal.with_children(|parent| {
        parent
            .spawn((
                Node {
                    width: px((size.x - 24.).clamp(240., 560.)),
                    max_height: px((size.y - 24.).max(100.)),
                    padding: UiRect::all(px(12.)),
                    border: UiRect::all(px(1.)),
                    overflow: Overflow::clip(),
                    ..container(FlexDirection::Column, 6.)
                },
                BorderColor::all(MUTED),
                BackgroundColor(SURFACE),
            ))
            .with_children(|parent| {
                match &canvas.dialog {
                    Dialog::Canvases(paths) => {
                        let title = if paths.is_some() {
                            "Add to canvas"
                        } else {
                            "Open canvas"
                        };
                        parent.spawn(label(title, 17., INK));
                        for (index, saved) in
                            canvas.book.as_ref().unwrap().canvases().iter().enumerate()
                        {
                            button(
                                parent,
                                format!("{} ({})", saved.name, saved.tiles.len()),
                                Action::Use(index),
                            );
                        }
                        button(parent, "New canvas…", Action::New);
                    }
                    Dialog::New(_) => {
                        parent.spawn(label("New canvas", 17., INK));
                        parent.spawn(label(format!("Name  {}▏", canvas.name), 14., INK));
                        button(parent, "Create", Action::Create);
                    }
                    Dialog::Paths {
                        query,
                        selected,
                        offset,
                    } => {
                        let page = ((size.y - 215.) / 34.).floor().clamp(2., 14.) as usize;
                        let lower = query.to_lowercase();
                        let matches = repo
                            .files
                            .iter()
                            .filter(|file| file.path.to_lowercase().contains(&lower));
                        parent.spawn(label("Add files", 17., INK));
                        parent.spawn(label(format!("Search  {query}▏"), 14., INK));
                        for file in matches.clone().skip(*offset).take(page) {
                            let mark = if selected.contains(&file.path) {
                                "✓"
                            } else {
                                "□"
                            };
                            button(
                                parent,
                                format!("{mark} {}", file.path),
                                Action::Toggle(file.path.clone()),
                            );
                        }
                        parent
                            .spawn(Node {
                                min_height: px(28.),
                                ..container(FlexDirection::Row, 4.)
                            })
                            .with_children(|parent| {
                                if *offset > 0 {
                                    button(
                                        parent,
                                        "Previous",
                                        Action::SourcePage(-(page as isize)),
                                    );
                                }
                                if matches.skip(offset + page).next().is_some() {
                                    button(parent, "Next", Action::SourcePage(page as isize));
                                }
                                if !selected.is_empty() {
                                    button(
                                        parent,
                                        if selected.len() == 1 {
                                            "Add 1 file".into()
                                        } else {
                                            format!("Add {} files", selected.len())
                                        },
                                        Action::Add,
                                    );
                                }
                            });
                    }
                    Dialog::Connection(index) => {
                        if let Some(edge) = canvas.connection_edges.get(*index) {
                            parent.spawn(label(
                                format!("{} → {}", edge.from.path, edge.to.path),
                                14.,
                                INK,
                            ));
                            button(
                                parent,
                                "Remove connection",
                                Action::RemoveConnection(*index),
                            );
                        }
                        button(parent, "Cancel", Action::Cancel);
                    }
                    Dialog::None | Dialog::Document(_) => {}
                }
                if matches!(canvas.dialog, Dialog::New(_)) || !canvas.status.is_empty() {
                    parent.spawn((
                        Node {
                            height: px(17.),
                            ..default()
                        },
                        label(canvas.status.clone(), 13., MUTED),
                    ));
                }
                button(parent, "Cancel", Action::Cancel);
            });
    });
}

pub(super) fn world_camera(
    mut commands: Commands,
    canvas: Res<Canvas>,
    repo: Res<Repo>,
    mut player: Query<(Entity, &mut Camera), PlayerCamera>,
    mut picker: Query<(Entity, &mut Camera), (With<PickerCamera>, Without<Camera3d>)>,
) {
    use bevy::ui::IsDefaultUiCamera;
    let Ok((world, mut camera)) = player.single_mut() else {
        return;
    };
    let show_picker = !picker.is_empty() && repo.0.files.is_empty();
    if let Ok((panel, mut view)) = picker.single_mut()
        && view.is_active != show_picker
    {
        view.is_active = show_picker;
        let (old, new) = if show_picker {
            (world, panel)
        } else {
            (panel, world)
        };
        commands.entity(old).remove::<IsDefaultUiCamera>();
        commands.entity(new).insert(IsDefaultUiCamera);
    }
    // The fullscreen overlay has its own UI target. Keep the default target for reopening.
    let active = !show_picker && canvas.overlay_camera().is_none();
    if camera.is_active != active {
        camera.is_active = active;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn fullscreen_canvas_suspends_city_rendering_until_close() {
        use bevy::ui::IsDefaultUiCamera;
        use bevy::winit::{UpdateMode, WinitSettings};
        let mut app = App::new();
        app.insert_resource(Repo(repository_picker::empty()))
            .init_resource::<city_navigation::Navigation>()
            .init_resource::<Time<Real>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<listing::Listing>()
            .init_resource::<file_facade::ChangesOnly>()
            .init_resource::<agent_session::Session>()
            .init_resource::<review_party::Party>()
            .init_resource::<terminal::Terminal>()
            .init_resource::<Canvas>()
            .add_systems(Update, world_camera);
        city_render::install(&mut app);
        let city = app
            .world_mut()
            .spawn((Camera3d::default(), IsDefaultUiCamera))
            .id();
        let overlay = app.world_mut().spawn(Camera2d).id();
        let active = |app: &App, entity| app.world().get::<Camera>(entity).unwrap().is_active;
        app.update();
        let world = app.world_mut();
        let picker = world
            .query_filtered::<Entity, With<PickerCamera>>()
            .single(world)
            .unwrap();
        assert!(active(&app, picker) && !active(&app, city));
        assert!(app.world().get::<IsDefaultUiCamera>(picker).is_some());
        assert!(app.world().get::<IsDefaultUiCamera>(city).is_none());
        app.world_mut()
            .resource_mut::<Repo>()
            .0
            .files
            .push(repo_world::File {
                path: "main.rs".into(),
                before: None,
                after: None,
                change: Change::Added,
                position: [0.; 2],
            });
        app.world_mut().spawn(physics::Lifetime(3.));
        app.world_mut()
            .resource_mut::<file_facade::ChangesOnly>()
            .enabled = true;
        app.update();
        assert!(!active(&app, picker) && active(&app, city));
        assert!(app.world().get::<IsDefaultUiCamera>(picker).is_none());
        assert!(app.world().get::<IsDefaultUiCamera>(city).is_some());
        app.insert_resource(Canvas {
            target: true,
            elapsed: FULL,
            camera: Some(overlay),
            ..default()
        });
        app.update();
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(std::time::Duration::from_secs(2));
        app.update();
        assert!(!active(&app, city) && !active(&app, picker));
        assert!(matches!(
            app.world().resource::<WinitSettings>().focused_mode,
            UpdateMode::Reactive { .. }
        ));
        let background = |app: &App| app.world().resource::<WinitSettings>().unfocused_mode;
        assert_eq!(
            background(&app),
            UpdateMode::reactive_low_power(std::time::Duration::from_millis(500))
        );
        app.world_mut().resource_mut::<terminal::Terminal>().active = true;
        app.update();
        assert_eq!(
            background(&app),
            UpdateMode::reactive_low_power(std::time::Duration::from_millis(200))
        );
        app.insert_resource(Canvas::default());
        app.update();
        assert!(active(&app, city));
        assert_eq!(
            app.world().resource::<WinitSettings>().focused_mode,
            UpdateMode::Continuous
        );
    }

    #[test]
    fn canvas_can_pan_past_origin_and_empty_space_in_every_direction() {
        let mut model = model::Canvas::new("Changes");
        model.pan = [-300., -200.];
        let layout = Layout::new(Vec2::new(1280., 800.), &model, &focus::Reading::default());
        assert_eq!(layout.pan, Vec2::new(-300., -200.));
        assert_eq!(Layout::clamp(Vec2::new(600., 800.)), Vec2::new(600., 800.));
        assert_eq!(Layout::clamp(Vec2::ZERO), Vec2::ZERO);
        assert_eq!(
            layout.tile_at(Vec2::new(10., 80.), &model.tiles, None),
            None
        );
    }
    #[test]
    fn moving_panes_reuse_content_until_geometry_settles() {
        let key = PaneKey {
            rows: 24,
            code_width: 80,
            footer: true,
            zoom: 1.,
            content: 1,
            viewport: default(),
            positioned: true,
            focus: false,
            selection: None,
            change: None,
        };
        let resized = PaneKey {
            rows: 12,
            code_width: 40,
            footer: false,
            ..key.clone()
        };
        assert!(key.can_reuse(&resized, true));
        assert!(!key.can_reuse(&resized, false));
        let changed = PaneKey {
            content: 2,
            ..resized
        };
        assert!(!key.can_reuse(&changed, true));
    }
}
