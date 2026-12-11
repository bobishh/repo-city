//! Two city presentation surfaces for the active conversation and sketch.
use super::*;
use review_party::BoardContent;
mod document;
mod input;
mod page;
use page::Page;

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 608;
const INK: [f32; 3] = [0.63, 0.91, 0.85];
const BODY: [f32; 3] = [0.84, 0.89, 0.91];

#[derive(Resource)]
pub(super) struct Placement {
    pub transforms: [Transform; 2],
    pub size: Vec2,
}

fn surfaces(transforms: [Transform; 2], size: Vec2) -> [Vec<Transform>; 2] {
    transforms.map(|transform| vec![transform.with_scale(size.extend(1.))])
}

struct Landmark {
    center: Vec2,
    width: f32,
    height: f32,
    base: f32,
}

impl Landmark {
    fn displays(&self) -> Vec<Transform> {
        let [x, z] = self.center.to_array();
        let y = self.base + self.height * 0.5;
        let size = Vec3::new(self.width, self.height, 1.);
        vec![
            Transform::from_xyz(x, y, z + self.height * 0.5).with_scale(size),
            Transform::from_xyz(x, y, z - self.height * 0.5)
                .with_rotation(Quat::from_rotation_y(std::f32::consts::PI))
                .with_scale(size),
            Transform::from_xyz(x, self.base + self.height, z)
                .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
                .with_scale(size),
        ]
    }
}

fn landmarks(repo: &Repository) -> Option<[Landmark; 2]> {
    let (min, max) = repo
        .districts
        .iter()
        .map(|district| {
            let position = Vec2::from_array(district.position);
            (position, position + Vec2::from_array(district.size))
        })
        .reduce(|(min, max), (start, end)| (min.min(start), max.max(end)))?;
    let extent = max - min;
    let width = (extent.max_element() * 0.32).max(145.);
    let ratio = HEIGHT as f32 / WIDTH as f32;
    let roof = repo
        .files
        .iter()
        .map(|file| listing::block_size(file).y)
        .fold(0., f32::max);
    let base = (roof - width * ratio * 0.55).max(2.);
    let widths = [width, width * 1.24];
    let gap = width * 0.12;
    let center = (min.x + max.x) * 0.5;
    Some(std::array::from_fn(|index| {
        let width = widths[index];
        let height = width * ratio;
        let x = if index == 0 {
            center - (gap + widths[1]) * 0.5
        } else {
            center + (gap + widths[0]) * 0.5
        };
        Landmark {
            center: Vec2::new(x, min.y - gap - height * 0.5),
            width,
            height,
            base,
        }
    }))
}

pub(super) fn project_bounds(repo: &Repository) -> Option<(Vec2, Vec2, f32)> {
    let boards = landmarks(repo)?;
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    let mut roof: f32 = 0.;
    for board in boards {
        let radius = Vec2::new(board.width, board.height) * 0.5;
        min = min.min(board.center - radius);
        max = max.max(board.center + radius);
        roof = roof.max(board.base + board.height);
    }
    Some((min, max, roof))
}

#[derive(Default)]
struct Boards {
    panels: Option<[Vec<Entity>; 2]>,
    textures: Option<[Handle<Image>; 2]>,
    previous: Option<(bool, BoardContent)>,
    pages: [Option<Page>; 2],
    offsets: [f32; 2],
    next_update: f64,
    readme: document::Readme,
    waiting_for_asset: bool,
    #[cfg(not(target_arch = "wasm32"))]
    local_scope: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    draft: Option<sketch::Sketch>,
    #[cfg(not(target_arch = "wasm32"))]
    next_draft_check: f64,
    #[cfg(not(target_arch = "wasm32"))]
    feature: Option<feature_construction::Board>,
}

#[derive(Component)]
struct Board {
    index: usize,
    size: Vec2,
    scrollable: bool,
}

#[derive(Resource, Default)]
struct Scroll([f32; 2]);

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ScrollInput;

pub(super) struct Plugin;
impl bevy::app::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Scroll>()
            .add_systems(
                Update,
                input::route
                    .in_set(ScrollInput)
                    .before(super::flight)
                    .before(city_navigation::navigate)
                    .before(listing::controls)
                    .before(super::interaction),
            )
            .add_systems(
                Update,
                update.after(review_party::ProjectRoom).after(ScrollInput),
            );
    }
}

fn update(
    mut commands: Commands,
    repo: Res<Repo>,
    set: Res<WorldSet>,
    time: Res<Time>,
    party: Res<review_party::Party>,
    placement: Option<Res<Placement>>,
    #[cfg(not(target_arch = "wasm32"))] agent: Res<agent_session::Session>,
    #[cfg(not(target_arch = "wasm32"))] construction: Option<
        Res<feature_construction::Construction>,
    >,
    mut state: Local<Boards>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut scroll: ResMut<Scroll>,
) {
    let delta = std::mem::take(&mut scroll.0);
    let Some(district) = repo.0.districts.first() else {
        if let Some(panels) = state.panels.take() {
            for panel in panels.into_iter().flatten() {
                commands.entity(panel).despawn();
            }
            *state = default();
        }
        return;
    };
    if repo.is_changed() || state.panels.is_none() {
        state.readme.select(&repo.0);
        let front = repo
            .0
            .districts
            .iter()
            .map(|district| district.position[1])
            .fold(f32::INFINITY, f32::min);
        let center = district.position[0] + district.size[0] / 2.;
        let displays = if let Some(placement) = placement.as_ref() {
            surfaces(placement.transforms, placement.size)
        } else if set.representation == "facades" {
            landmarks(&repo.0)
                .expect("nonempty city")
                .map(|board| board.displays())
        } else {
            surfaces(
                [-12., 12.].map(|offset| Transform::from_xyz(center + offset, 7., front - 10.)),
                Vec2::new(22., 13.),
            )
        };
        if let Some(panels) = &state.panels {
            for (panel, transform) in panels.iter().flatten().zip(displays.into_iter().flatten()) {
                commands.entity(*panel).insert(transform);
            }
        } else {
            let textures = [
                images.add(canvas(&set, "Chat").image()),
                images.add(canvas(&set, "Documents").image()),
            ];
            let mesh = meshes.add(Rectangle::from_size(Vec2::ONE));
            state.panels = Some(std::array::from_fn(|_| Vec::new()));
            let panels = state.panels.as_mut().unwrap();
            for (index, transforms) in displays.into_iter().enumerate() {
                let material = materials.add(StandardMaterial {
                    base_color_texture: Some(textures[index].clone()),
                    unlit: !set.is_abyss(),
                    ..default()
                });
                for (face, transform) in transforms.into_iter().enumerate() {
                    let name = match (index, face) {
                        (0, 0) => "Chat board",
                        (1, 0) => "Document board",
                        (0, 2) => "Chat board roof",
                        (1, 2) => "Document board roof",
                        _ => "Board rear display",
                    };
                    panels[index].push(
                        commands
                            .spawn((
                                Name::new(name),
                                Mesh3d(mesh.clone()),
                                Board {
                                    index,
                                    size: Vec2::ONE,
                                    scrollable: false,
                                },
                                MeshMaterial3d(material.clone()),
                                transform,
                                bevy::light::NotShadowCaster,
                            ))
                            .id(),
                    );
                }
            }
            state.textures = Some(textures);
        }
    }
    let now = time.elapsed_secs_f64();
    let mut redraw = [false; 2];
    if now >= state.next_update {
        state.next_update = now + 0.25;
        let room = party.board_content();
        let shared = room.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let content = room.unwrap_or_else(|| {
            if now >= state.next_draft_check || state.local_scope.as_ref() != Some(&repo.0.root) {
                state.next_draft_check = now + 1.;
                state.local_scope = Some(repo.0.root.clone());
                state.draft = repo.0.root.to_str().and_then(sketch::staged);
            }
            BoardContent {
                chat: agent.chat_board(),
                sketch: state.draft.clone(),
            }
        });
        #[cfg(target_arch = "wasm32")]
        let content = room.unwrap_or_default();
        let current_document = content.sketch.clone().or_else(|| state.readme.get(&repo.0));
        #[cfg(not(target_arch = "wasm32"))]
        let feature = construction.and_then(|state| state.board(&repo.0, shared));
        let new_scope = state
            .previous
            .as_ref()
            .is_none_or(|(was_shared, _)| *was_shared != shared);
        redraw[0] = new_scope
            || state
                .previous
                .as_ref()
                .is_some_and(|(_, previous)| content.chat != previous.chat);
        if redraw[0] {
            let follow = new_scope
                || state.pages[0]
                    .as_ref()
                    .is_none_or(|page| state.offsets[0] >= page.scroll_limit() - 1.);
            let page = layout_chat(&set, shared, &content);
            if follow {
                state.offsets[0] = page.scroll_limit();
            }
            state.pages[0] = Some(page);
        }
        let new_document = new_scope
            || state
                .previous
                .as_ref()
                .is_some_and(|(_, previous)| current_document != previous.sketch);
        #[cfg(not(target_arch = "wasm32"))]
        let (feature_changed, board_switched) = (
            feature != state.feature,
            feature.as_ref().map(|board| &board.goal)
                != state.feature.as_ref().map(|board| &board.goal),
        );
        #[cfg(target_arch = "wasm32")]
        let (feature_changed, board_switched) = (false, false);
        redraw[1] = new_document || feature_changed || state.waiting_for_asset;
        if redraw[1] {
            let repository_document = || document::layout(&repo.0, current_document.as_ref());
            #[cfg(not(target_arch = "wasm32"))]
            let (page, waiting) = feature
                .as_ref()
                .map_or_else(repository_document, |board| (layout_feature(board), false));
            #[cfg(target_arch = "wasm32")]
            let (page, waiting) = repository_document();
            state.pages[1] = Some(page);
            state.waiting_for_asset = waiting;
            if new_document || board_switched {
                state.offsets[1] = 0.;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            state.feature = feature;
        }
        state.previous = Some((
            shared,
            BoardContent {
                sketch: current_document,
                ..content
            },
        ));
    }
    let state = &mut *state;
    if let (Some(panels), Some(textures)) = (&state.panels, &state.textures) {
        for index in 0..2 {
            let Some(page) = &state.pages[index] else {
                continue;
            };
            let limit = page.scroll_limit();
            let offset = (state.offsets[index] + delta[index]).clamp(0., limit);
            if (redraw[index] || offset != state.offsets[index])
                && let Some(mut image) = images.get_mut(&textures[index])
            {
                *image = page.image(&set, offset);
            }
            if redraw[index] {
                for panel in &panels[index] {
                    commands
                        .entity(*panel)
                        .entry::<Board>()
                        .and_modify(move |mut board| board.scrollable = limit > 0.);
                }
            }
            state.offsets[index] = offset;
        }
    }
}

fn background(set: &WorldSet) -> [u8; 3] {
    set.background
        .map(|value| (value.clamp(0., 1.) * 255.) as u8)
}

fn canvas(set: &WorldSet, title: &str) -> code_texture::Canvas {
    let mut canvas = code_texture::Canvas::new(WIDTH, HEIGHT);
    let (rim, header, ink) = if set.is_library() {
        ([128, 93, 61], [55, 40, 30], [0.99, 0.89, 0.73])
    } else {
        ([25, 55, 63], [13, 31, 39], INK)
    };
    canvas.rect(0, 0, WIDTH, HEIGHT, rim);
    canvas.rect(4, 4, WIDTH - 8, HEIGHT - 8, background(set));
    canvas.rect(4, 4, WIDTH - 8, 88, header);
    canvas.text(title, 34., 64., 43., |_| ink);
    canvas
}

fn layout_chat(set: &WorldSet, shared: bool, content: &BoardContent) -> Page {
    let mut page = Page::new(if shared { "Room chat" } else { "Chat" });
    let ink = if set.is_library() {
        [0.99, 0.89, 0.73]
    } else {
        INK
    };
    for entry in &content.chat {
        page.text(&entry.login, 25., ink, false);
        page.text(&entry.text, 22., BODY, false);
        page.gap(14.);
    }
    if content.chat.is_empty() {
        let message = if shared {
            "Messages from this room appear here."
        } else if set.is_library() {
            "Open Chat on Stone Pad."
        } else {
            "Open Chat on VibePad."
        };
        page.text(message, 27., BODY, false);
    }
    page
}

#[cfg(not(target_arch = "wasm32"))]
fn layout_feature(board: &feature_construction::Board) -> Page {
    let mut page = Page::new("Feature plan");
    let goal: String = board.goal.chars().take(240).collect();
    page.text(&goal, 38., INK, false);
    page.text(&board.status, 31., BODY, false);
    if let Some(blocker) = &board.blocker {
        let blocker = blocker.chars().take(220).collect::<String>();
        page.gap(8.);
        page.text(
            &format!("Blocked · {blocker}"),
            31.,
            [0.98, 0.62, 0.4],
            false,
        );
    }
    page.gap(12.);
    for (task, status) in &board.tasks {
        page.text(&format!("{status} · {task}"), 28., BODY, false);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_boards_scale_to_the_city_and_expose_a_roof_and_two_street_faces() {
        let mut repo = repository_picker::empty();
        repo.districts.push(repo_world::District {
            name: "/".into(),
            position: [0., 0.],
            size: [800., 500.],
        });
        let [chat, document] = landmarks(&repo).unwrap();
        assert!(chat.width > 200. && document.width > chat.width);
        assert!(chat.center.x + chat.width / 2. < document.center.x - document.width / 2.);
        for board in [chat, document] {
            let faces = board.displays();
            assert!(faces[0].translation.z < 0.);
            assert!(faces[0].local_z().dot(Vec3::Z) > 0.99);
            assert!(faces[1].local_z().dot(Vec3::NEG_Z) > 0.99);
            assert!(faces[2].local_z().dot(Vec3::Y) > 0.99);
        }
    }
}
