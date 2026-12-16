//! Keep the comparison intact while materializing the city near the camera.
use std::collections::HashMap;

use super::*;
use world_set::city_highlight::{FileTasks, Tint, WALL_ALPHA};

const CELL: f32 = 160.;
pub(super) const RADIUS: f32 = 640.;
pub(super) const EAGER_FILES: usize = 160;
const FILE_LIMIT: usize = 5000;
const CITY_DETAIL_LIMIT: usize = 384;
const CITY_DETAIL_RADIUS: f32 = 320.;
const DISTRICT_LIMIT: usize = 256;
const SPAWNS_PER_FRAME: usize = 24;
const REMOVALS_PER_FRAME: usize = 48;
const DISTRICT_VERTICES: usize = 4;
const BUILDING_VERTICES: usize = 16;
const DISTANT_CHUNK_SIZE: usize = 256;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) enum Item {
    File(usize),
    District(usize),
}

#[derive(Clone, Copy)]
pub(super) enum Detail {
    ProjectMap,
    City,
    Standard,
}

pub(super) fn project_map(navigation: &city_navigation::Navigation) -> bool {
    navigation.overview_level() == Some(city_navigation::Overview::Project)
}

#[derive(Component)]
pub(super) struct DistrictPart(pub usize);

#[derive(Default, Resource)]
pub(super) struct Stream {
    cells: HashMap<IVec2, Vec<Item>>,
    resident: HashSet<Item>,
    desired: Vec<Item>,
    retiring: Vec<Item>,
    checked: usize,
    eye_cell: Option<IVec2>,
}

fn cell(point: Vec2) -> IVec2 {
    (point / CELL).floor().as_ivec2()
}

impl Stream {
    pub(super) fn reset(&mut self, repo: &Repository) {
        *self = Self::default();
        if repo.files.len() <= EAGER_FILES {
            self.desired
                .extend((0..repo.districts.len()).map(Item::District));
            self.desired.extend((0..repo.files.len()).map(Item::File));
        }
        for (index, file) in repo.files.iter().enumerate() {
            self.cells
                .entry(cell(file.position.into()))
                .or_default()
                .push(Item::File(index));
        }
        for (index, district) in repo.districts.iter().enumerate() {
            let start = Vec2::from_array(district.position);
            let min = cell(start);
            let max = cell(start + Vec2::from_array(district.size));
            for x in min.x..=max.x {
                for y in min.y..=max.y {
                    self.cells
                        .entry(IVec2::new(x, y))
                        .or_default()
                        .push(Item::District(index));
                }
            }
        }
    }

    pub(super) fn refresh_files(&mut self, files: &HashSet<usize>) {
        for &file in files {
            self.resident.remove(&Item::File(file));
        }
        self.checked = 0;
    }

    pub(super) fn distant_file_at_ray(
        &self,
        repo: &Repository,
        focus: &file_facade::ChangesOnly,
        origin: Vec3,
        direction: Vec3,
        mut distance: f32,
    ) -> Option<(file_facade::Aim, f32)> {
        let mut nearest = None;
        // The stream indexes station centers. Expand each cell by half a station
        // so a ray can hit a wall protruding into an adjacent cell.
        let margin = Vec2::splat(listing::WIDTH * DISTANT_HALF_WIDTH);
        for (&cell, items) in &self.cells {
            let min = cell.as_vec2() * CELL - margin;
            let max = min + Vec2::splat(CELL) + 2. * margin;
            if ray_box(
                origin,
                direction,
                Vec3::new(min.x, f32::NEG_INFINITY, min.y),
                Vec3::new(max.x, f32::INFINITY, max.y),
            )
            .is_none_or(|entry| entry >= distance)
            {
                continue;
            }
            for &item in items {
                let Item::File(index) = item else { continue };
                let file = &repo.files[index];
                if self.resident.contains(&item) || !focus.includes(file) {
                    continue;
                }
                let size = listing::block_size(file);
                let half = size.xz() * DISTANT_HALF_WIDTH;
                let [x, z] = file.position;
                let [top, floor] = distant_building_heights(file, focus, size);
                let min = Vec3::new(x - half.x, floor, z - half.y);
                let max = Vec3::new(x + half.x, top, z + half.y);
                if let Some((aim, hit)) =
                    file_facade::Aim::at_ray(index, origin, direction, min, max)
                    && hit < distance
                {
                    distance = hit;
                    nearest = Some((aim, hit));
                }
            }
        }
        nearest
    }

    pub(super) fn next(
        &mut self,
        repo: &Repository,
        eye: Vec2,
        selected: usize,
        detail: Detail,
    ) -> (HashSet<Item>, Vec<Item>) {
        let (radius, file_limit, stream) = match detail {
            Detail::ProjectMap => {
                self.eye_cell = None;
                self.retiring.clear();
                self.checked = 0;
                return (std::mem::take(&mut self.resident), Vec::new());
            }
            Detail::City => (
                CITY_DETAIL_RADIUS,
                CITY_DETAIL_LIMIT,
                repo.files.len() > EAGER_FILES,
            ),
            Detail::Standard => (RADIUS, FILE_LIMIT, repo.files.len() > EAGER_FILES),
        };
        let eye_cell = cell(eye);
        if stream && self.eye_cell != Some(eye_cell) {
            self.eye_cell = Some(eye_cell);
            let center = (eye_cell.as_vec2() + Vec2::splat(0.5)) * CELL;
            let min = cell(center - Vec2::splat(radius));
            let max = cell(center + Vec2::splat(radius));
            let mut candidates = HashSet::new();
            for x in min.x..=max.x {
                for y in min.y..=max.y {
                    if let Some(items) = self.cells.get(&IVec2::new(x, y)) {
                        candidates.extend(items.iter().copied());
                    }
                }
            }
            let mut nearby = candidates
                .into_iter()
                .filter_map(|item| {
                    let point = match item {
                        Item::File(index) => Vec2::from_array(repo.files[index].position),
                        Item::District(index) => {
                            let district = &repo.districts[index];
                            let min = Vec2::from_array(district.position);
                            center.clamp(min, min + Vec2::from_array(district.size))
                        }
                    };
                    let distance = center.distance_squared(point);
                    (distance <= radius * radius).then_some((item, distance))
                })
                .collect::<Vec<_>>();
            nearby.sort_unstable_by(|(a, ad), (b, bd)| ad.total_cmp(bd).then_with(|| a.cmp(b)));
            let (mut files, mut districts) = (0, 0);
            self.desired = nearby
                .into_iter()
                .filter_map(|(item, _)| {
                    let (count, limit) = match item {
                        Item::File(_) => (&mut files, file_limit),
                        Item::District(_) => (&mut districts, DISTRICT_LIMIT),
                    };
                    *count += 1;
                    (*count <= limit).then_some(item)
                })
                .collect();
            let desired: HashSet<_> = self.desired.iter().copied().collect();
            self.retiring = self.resident.difference(&desired).copied().collect();
            self.retiring.sort_unstable();
            self.checked = 0;
        }
        let mut evicted = HashSet::new();
        for _ in 0..REMOVALS_PER_FRAME {
            let Some(item) = self.retiring.pop() else {
                break;
            };
            if self.resident.remove(&item) {
                evicted.insert(item);
            }
        }
        let limit = if stream {
            SPAWNS_PER_FRAME
        } else {
            self.desired.len()
        };
        let first = Item::File(selected);
        let mut spawned = Vec::new();
        if stream && !self.resident.contains(&first) && self.desired.contains(&first) {
            self.resident.insert(first);
            spawned.push(first);
        }
        while spawned.len() < limit
            && let Some(&item) = self.desired.get(self.checked)
        {
            self.checked += 1;
            if self.resident.insert(item) {
                spawned.push(item);
            }
        }
        (evicted, spawned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_city_uses_a_batched_mesh_on_the_project_map() {
        let mut repo = repository_picker::empty();
        repo.files.push(repo_world::File {
            path: "README.md".into(),
            before: None,
            after: None,
            change: Change::Added,
            position: [10., 10.],
        });
        repo.districts.push(repo_world::District {
            name: "root".into(),
            position: [0., 0.],
            size: [40., 40.],
        });
        let mut navigation = city_navigation::Navigation::default();
        navigation.open_project_map(Transform::default(), &repo, 1.6, false, true);
        let mut app = App::new();
        app.insert_resource(Repo(repo))
            .insert_resource(WorldSet::load(None).unwrap())
            .insert_resource(navigation)
            .init_resource::<file_facade::ChangesOnly>()
            .init_resource::<FileTasks>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, draw_distant_city);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&DistantCity>().iter(world).count(), 1);
        app.insert_resource(city_navigation::Navigation::default());
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&DistantCity>().iter(world).count(), 1);
    }

    #[test]
    fn flight_streams_nearby_buildings_in_bounded_batches_without_pruning_search_paths() {
        let mut repo = repository_picker::empty();
        repo.files = (0..6000)
            .map(|index| repo_world::File {
                path: format!("src/{index:04}.rs"),
                before: None,
                after: None,
                change: Change::Added,
                position: [(index % 100) as f32 * 27., (index / 100) as f32 * 30.],
            })
            .collect();
        let mut stream = Stream::default();
        stream.reset(&repo);
        let (_, first) = stream.next(&repo, Vec2::ZERO, 0, Detail::Standard);
        assert_eq!(first.len(), SPAWNS_PER_FRAME);
        assert_eq!(first[0], Item::File(0));
        assert!(!first.contains(&Item::File(5999)));
        let (_, second) = stream.next(&repo, Vec2::ZERO, 0, Detail::Standard);
        assert_eq!(second.len(), SPAWNS_PER_FRAME);
        assert!(second.iter().all(|file| !first.contains(file)));
        let (left, arrived) = stream.next(
            &repo,
            repo.files[5999].position.into(),
            5999,
            Detail::Standard,
        );
        assert!(first.iter().all(|item| left.contains(item)));
        assert_eq!(arrived.len(), SPAWNS_PER_FRAME);
        assert_eq!(arrived[0], Item::File(5999));
        assert_eq!(repo.files.len(), 6000);
    }

    #[test]
    fn project_map_evicts_detail_and_flight_reloads_the_selected_file_first() {
        let mut repo = repository_picker::empty();
        repo.files = (0..200)
            .map(|index| repo_world::File {
                path: format!("{index:03}.rs"),
                before: None,
                after: None,
                change: Change::Added,
                position: [index as f32 * 25., 0.],
            })
            .collect();
        let mut stream = Stream::default();
        stream.reset(&repo);
        let (_, near) = stream.next(&repo, Vec2::ZERO, 0, Detail::City);
        assert!(!near.is_empty());
        assert!(!near.contains(&Item::File(199)));
        let (removed, spawned) = stream.next(&repo, Vec2::ZERO, 0, Detail::ProjectMap);
        assert_eq!(removed, near.into_iter().collect::<HashSet<_>>());
        assert!(spawned.is_empty());
        let (_, arrived) = stream.next(&repo, repo.files[199].position.into(), 199, Detail::City);
        assert_eq!(arrived[0], Item::File(199));
    }

    #[test]
    fn city_geometry_distant_walls_show_added_and_modified_files() {
        let mut repo = repository_picker::empty();
        repo.files = [
            Change::Added,
            Change::Removed,
            Change::Modified,
            Change::Unchanged,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, change)| repo_world::File {
            path: format!("{index}.rs"),
            before: None,
            after: None,
            change,
            position: [index as f32 * 20., 0.],
        })
        .collect();
        let set = WorldSet::load(None).unwrap();
        let mesh = distant_city(
            &repo,
            &file_facade::ChangesOnly::default(),
            &set,
            &FileTasks::default(),
        );
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("far colors missing")
        };
        let neutral = Color::srgb_u8(
            code_texture::FACADE_GLASS[0],
            code_texture::FACADE_GLASS[1],
            code_texture::FACADE_GLASS[2],
        )
        .to_linear()
        .to_f32_array();
        for (file, building) in repo
            .files
            .iter()
            .zip(colors.chunks_exact(BUILDING_VERTICES))
        {
            let status = set.change(&file.change).to_linear().to_f32_array();
            assert!(
                building[..4].iter().all(|color| *color == status),
                "roof rim must keep {:?}",
                file.change
            );
            for color in &building[8..] {
                if matches!(file.change, Change::Added | Change::Modified) {
                    assert!(
                        color[1] > neutral[1] && color[1] > color[0] && color[1] > color[2],
                        "distant {:?} building should have green walls",
                        file.change
                    );
                } else {
                    assert_eq!(*color, neutral);
                }
            }
        }
    }

    #[test]
    fn free_flight_draws_distant_districts_and_buildings_beyond_the_stream_limit() {
        let mut repo = repository_picker::empty();
        repo.districts.push(repo_world::District {
            name: "remote".into(),
            position: [4000., 20.],
            size: [120., 80.],
        });
        repo.files = (0..=FILE_LIMIT)
            .map(|index| repo_world::File {
                path: format!("remote/{index}.bin"),
                before: None,
                after: None,
                change: Change::Unchanged,
                position: [4000. + index as f32 * 20., 40.],
            })
            .collect();
        let last = repo.files.last().unwrap().position[0];
        let mut app = App::new();
        app.insert_resource(Repo(repo))
            .insert_resource(WorldSet::load(None).unwrap())
            .init_resource::<city_navigation::Navigation>()
            .init_resource::<file_facade::ChangesOnly>()
            .init_resource::<FileTasks>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .add_systems(Update, draw_distant_city);
        app.update();
        let world = app.world_mut();
        let chunks: Vec<_> = world
            .query::<(&DistantCity, &Mesh3d)>()
            .iter(world)
            .map(|(chunk, mesh)| (chunk.files.clone(), mesh.0.clone()))
            .collect();
        let meshes = world.resource::<Assets<Mesh>>();
        let handle = &chunks.iter().find(|(files, _)| files.start == 0).unwrap().1;
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) = meshes
            .get(handle)
            .unwrap()
            .attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("distant city must contain the district vertices")
        };
        assert!(vertices[0][0] > 3999.);
        let handle = &chunks
            .iter()
            .find(|(files, _)| files.contains(&FILE_LIMIT))
            .unwrap()
            .1;
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) = meshes
            .get(handle)
            .unwrap()
            .attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("distant city must contain districts and buildings");
        };
        assert!(
            vertices
                .iter()
                .any(|[x, y, _]| (*x - last).abs() < 10. && *y > 10.)
        );
        assert!(
            vertices
                .iter()
                .any(|[x, y, _]| (*x - last).abs() < 10. && y.abs() < 0.1)
        );
    }

    // Given a project map and detailed buildings, filtering and restoring at
    // intermediate frames must keep each map roof attached to its moving body.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn distant_buildings_follow_the_same_filter_motion_as_building_parts() {
        use file_facade::{Part, SinkPart, transform};
        use std::time::Duration;

        let mut repo = repository_picker::empty();
        repo.baseline = Some("base".into());
        repo.files = [Change::Modified, Change::Unchanged]
            .into_iter()
            .enumerate()
            .map(|(index, change)| repo_world::File {
                path: format!("src/file_{index}.rs"),
                before: None,
                after: Some(repo_world::Blob {
                    id: format!("blob-{index}"),
                    size: 4000,
                    mode: "100644".into(),
                }),
                change,
                position: [index as f32 * 20., 0.],
            })
            .collect();
        let set = WorldSet::load(None).unwrap();
        let mut app = App::new();
        app.insert_resource(Repo(repo.clone()))
            .insert_resource(Explorer::new(0))
            .insert_resource(Time::<()>::default())
            .init_resource::<file_facade::ChangesOnly>()
            .init_resource::<listing::Listing>()
            .init_resource::<city_navigation::Navigation>()
            .add_systems(Update, file_facade::lower_unchanged);
        let parts: Vec<_> = repo
            .files
            .iter()
            .map(|file| {
                let size = listing::block_size(file);
                let mut body = app.world_mut().spawn(transform(file, size, Part::Body));
                if file.change == Change::Unchanged {
                    body.insert(SinkPart::new(file, size, Part::Body));
                }
                body.id()
            })
            .collect();
        app.update();
        let mut mesh = distant_city(
            &repo,
            app.world().resource::<file_facade::ChangesOnly>(),
            &set,
            &FileTasks::default(),
        );
        let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR).unwrap() {
            bevy::mesh::VertexAttributeValues::Float32x4(colors) => colors.clone(),
            _ => panic!("project map uses linear RGBA colors"),
        };
        let indices = mesh.indices().unwrap().iter().collect::<Vec<_>>();
        for enabled in [true, false, true, false] {
            if app.world().resource::<file_facade::ChangesOnly>().enabled != enabled {
                app.world_mut()
                    .resource_mut::<file_facade::ChangesOnly>()
                    .toggle();
            }
            for _ in 0..10 {
                app.world_mut()
                    .resource_mut::<Time>()
                    .advance_by(Duration::from_millis(65));
                app.update();
                let filter = app.world().resource::<file_facade::ChangesOnly>();
                assert!(move_distant_buildings(
                    &mut mesh,
                    &repo.files,
                    repo.districts.len(),
                    filter
                ));
                let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) =
                    mesh.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("project map must contain roof positions");
                };
                assert_eq!(
                    vertices.len(),
                    BUILDING_VERTICES * 2,
                    "keep moving roofs until they sink below the street"
                );
                for (index, body) in parts.iter().enumerate() {
                    let body = app.world().get::<Transform>(*body).unwrap();
                    let top = body.translation.y + body.scale.y / 2.;
                    assert!(
                        (vertices[index * BUILDING_VERTICES][1] - (top - 0.05)).abs() < 0.0001,
                        "map roof {index} must move with the body while filter is {enabled}"
                    );
                }
                let rebuilt = distant_city(&repo, filter, &set, &FileTasks::default());
                let Some(bevy::mesh::VertexAttributeValues::Float32x3(rebuilt_vertices)) =
                    rebuilt.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!("rebuilt project map must contain roof positions");
                };
                assert_eq!(
                    vertices, rebuilt_vertices,
                    "streaming during a transition uses the same heights"
                );
                let Some(bevy::mesh::VertexAttributeValues::Float32x4(current_colors)) =
                    mesh.attribute(Mesh::ATTRIBUTE_COLOR)
                else {
                    panic!("project map must retain its colors");
                };
                assert_eq!(&colors, current_colors);
                assert_eq!(indices, mesh.indices().unwrap().iter().collect::<Vec<_>>());
            }
        }
    }
}

/// The city silhouette stays visible while detailed buildings enter and leave the stream.
#[derive(Component)]
pub(super) struct DistantCity {
    files: std::ops::Range<usize>,
}

impl DistantCity {
    fn districts<'a>(&self, repo: &'a Repository) -> &'a [repo_world::District] {
        if self.files.start == 0 {
            &repo.districts
        } else {
            &[]
        }
    }
}

pub(super) fn district_at_ray(repo: &Repository, origin: Vec3, direction: Vec3) -> Option<usize> {
    district_at_point(repo, district_ground_point(origin, direction)?)
}

pub(super) fn district_ground_point(origin: Vec3, direction: Vec3) -> Option<Vec2> {
    if direction.y.abs() < 0.00001 {
        return None;
    }
    let distance = (-0.15 - origin.y) / direction.y;
    if distance < 0. || !distance.is_finite() {
        return None;
    }
    Some((origin + direction * distance).xz())
}

pub(super) fn district_at_point(repo: &Repository, point: Vec2) -> Option<usize> {
    repo.districts.iter().position(|district| {
        let min = Vec2::from_array(district.position);
        let max = min + Vec2::from_array(district.size);
        point.cmpge(min).all() && point.cmplt(max).all()
    })
}

pub(super) fn draw_distant_city(
    mut commands: Commands,
    repo: Res<Repo>,
    focus: Res<file_facade::ChangesOnly>,
    tasks: Res<FileTasks>,
    set: Res<WorldSet>,
    navigation: Res<city_navigation::Navigation>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    maps: Query<(
        Entity,
        &DistantCity,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut previous_progress: Local<Option<f32>>,
) {
    let enabled = !repo.0.files.is_empty()
        && (set.representation == "facades" || repo.0.files.len() > EAGER_FILES);
    let tint = if set.is_abyss() {
        world_set::abyss::scene::distant_tint(navigation.overview())
    } else {
        Color::WHITE
    };
    let progress = focus.animation_progress();
    if enabled && !repo.is_changed() && !maps.is_empty() {
        let move_buildings = *previous_progress != Some(progress);
        let recolor = set.representation == "facades" && tasks.is_changed();
        if let Some((_, _, _, material)) = maps.iter().next()
            && materials
                .get(&material.0)
                .is_some_and(|existing| existing.base_color != tint)
            && let Some(mut existing) = materials.get_mut(&material.0)
        {
            existing.base_color = tint;
        }
        for (_, chunk, handle, _) in &maps {
            let recolor = recolor && tasks.affects(chunk.files.clone());
            if (move_buildings || recolor)
                && let Some(mut mesh) = meshes.get_mut(&handle.0)
            {
                let files = &repo.0.files[chunk.files.clone()];
                let districts = chunk.districts(&repo.0);
                if move_buildings {
                    move_distant_buildings(&mut mesh, files, districts.len(), &focus);
                }
                if recolor {
                    recolor_distant_buildings(&mut mesh, files, districts.len(), &set, &tasks);
                }
            }
        }
        *previous_progress = Some(progress);
        return;
    }
    if !enabled && maps.is_empty() {
        return;
    }
    for (entity, ..) in &maps {
        commands.entity(entity).despawn();
    }
    if enabled {
        *previous_progress = Some(progress);
        let material = materials.add(StandardMaterial {
            base_color: tint,
            unlit: true,
            cull_mode: None,
            ..default()
        });
        for start in (0..repo.0.files.len()).step_by(DISTANT_CHUNK_SIZE) {
            let chunk = DistantCity {
                files: start..(start + DISTANT_CHUNK_SIZE).min(repo.0.files.len()),
            };
            let mesh = distant_chunk(
                &repo.0.files[chunk.files.clone()],
                chunk.districts(&repo.0),
                &focus,
                &set,
                &tasks,
            );
            commands.spawn((
                chunk,
                bevy::light::NotShadowCaster,
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material.clone()),
            ));
        }
    }
}

const DISTANT_HALF_WIDTH: f32 = 0.48;

fn distant_building_heights(
    file: &repo_world::File,
    focus: &file_facade::ChangesOnly,
    size: Vec3,
) -> [f32; 2] {
    let floor = focus.vertical_offset(file, size);
    // Leave the stand-in inside the detailed facade to avoid z-fighting while it streams.
    [floor + (size.y - 0.05).max(0.05), floor]
}

fn move_distant_buildings(
    mesh: &mut Mesh,
    files: &[repo_world::File],
    districts: usize,
    focus: &file_facade::ChangesOnly,
) -> bool {
    let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    else {
        return false;
    };
    let first = districts * DISTRICT_VERTICES;
    if vertices.len() != first + files.len() * BUILDING_VERTICES {
        return false;
    }
    for (file, building) in files
        .iter()
        .zip(vertices[first..].chunks_exact_mut(BUILDING_VERTICES))
    {
        let [roof, floor] = distant_building_heights(file, focus, listing::block_size(file));
        for (corners, height) in building
            .chunks_exact_mut(DISTRICT_VERTICES)
            .zip([roof, roof, roof, floor])
        {
            for corner in corners {
                corner[1] = height;
            }
        }
    }
    true
}

fn distant_tones(file: &repo_world::File, set: &WorldSet, tasks: &FileTasks) -> [[f32; 4]; 4] {
    let glass = code_texture::FACADE_GLASS.map(|value| f32::from(value) / 255.);
    let neutral = color(glass).to_linear().to_f32_array();
    if set.is_abyss() {
        let tint = match file.change {
            Change::Unchanged => code_texture::Coverage::Closed
                .accent()
                .map(|value| f32::from(value) / 255.),
            Change::Added => set.added,
            Change::Removed => set.removed,
            Change::Modified => set.accent,
        };
        let trim = color(
            Vec3::from_array(glass)
                .lerp(Vec3::from_array(tint), 0.52)
                .to_array(),
        )
        .to_linear()
        .to_f32_array();
        return [
            trim,
            neutral,
            trim,
            color(set.shell).to_linear().to_f32_array(),
        ];
    }
    let tint = Tint::for_file(file, tasks);
    let status = match tint {
        Some(task @ Tint::Task(_)) => task.color(),
        _ => set.change(&file.change),
    };
    let wall = tint.map_or(neutral, |tint| {
        Vec4::from_array(neutral)
            .lerp(tint.color().to_linear().to_vec4(), WALL_ALPHA)
            .to_array()
    });
    [status.to_linear().to_f32_array(), wall, wall, wall]
}

fn recolor_distant_buildings(
    mesh: &mut Mesh,
    files: &[repo_world::File],
    districts: usize,
    set: &WorldSet,
    tasks: &FileTasks,
) -> bool {
    let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR)
    else {
        return false;
    };
    let first = districts * DISTRICT_VERTICES;
    if colors.len() != first + files.len() * BUILDING_VERTICES {
        return false;
    }
    for (file, building) in files
        .iter()
        .zip(colors[first..].chunks_exact_mut(BUILDING_VERTICES))
    {
        for (face, color) in building
            .chunks_exact_mut(DISTRICT_VERTICES)
            .zip(distant_tones(file, set, tasks))
        {
            face.fill(color);
        }
    }
    true
}

#[cfg(test)]
fn distant_city(
    repo: &Repository,
    focus: &file_facade::ChangesOnly,
    set: &WorldSet,
    tasks: &FileTasks,
) -> Mesh {
    distant_chunk(&repo.files, &repo.districts, focus, set, tasks)
}

fn distant_chunk(
    files: &[repo_world::File],
    districts: &[repo_world::District],
    focus: &file_facade::ChangesOnly,
    set: &WorldSet,
    tasks: &FileTasks,
) -> Mesh {
    use bevy::{
        asset::RenderAssetUsages,
        mesh::{Indices, PrimitiveTopology},
    };

    let corners = [
        Vec2::new(-1., -1.),
        Vec2::new(-1., 1.),
        Vec2::new(1., 1.),
        Vec2::new(1., -1.),
    ];
    let roof = [0, 1, 2, 0, 2, 3];
    let roof_trim = [
        0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7,
    ];
    let walls = [
        8, 12, 13, 8, 13, 9, 9, 13, 14, 9, 14, 10, 10, 14, 15, 10, 15, 11, 11, 15, 12, 11, 12, 8,
    ];
    let vertices = files.len() * BUILDING_VERTICES + districts.len() * DISTRICT_VERTICES;
    let mut positions = Vec::with_capacity(vertices);
    let mut colors = Vec::with_capacity(vertices);
    let mut indices = Vec::with_capacity(
        files.len() * (roof.len() + roof_trim.len() + walls.len()) + districts.len() * roof.len(),
    );
    let ink = |rgb: [f32; 3]| {
        let linear = color(rgb).to_linear();
        [linear.red, linear.green, linear.blue, 1.]
    };
    for district in districts {
        let size = Vec2::from_array(district.size);
        let min = Vec2::from_array(district.position);
        let center = min + size * 0.5;
        let first = positions.len() as u32;
        for corner in corners {
            let point = center + corner * (size - Vec2::splat(0.5)) * 0.5;
            positions.push([point.x, -0.15, point.y]);
            colors.push(ink(set.ground));
        }
        indices.extend(roof.map(|index| first + index));
    }
    for file in files {
        let size = listing::block_size(file);
        let [trim, roof_color, wall_top, wall_bottom] = distant_tones(file, set, tasks);
        let first = positions.len() as u32;
        let center = Vec2::from_array(file.position);
        let [top, floor] = distant_building_heights(file, focus, size);
        // Keep the Git or task trim distinct from the facade tint.
        for (height, scale, tone) in [
            (top, DISTANT_HALF_WIDTH, trim),
            (top, 0.456, roof_color),
            (top, DISTANT_HALF_WIDTH, wall_top),
            (floor, DISTANT_HALF_WIDTH, wall_bottom),
        ] {
            for corner in corners {
                let point = center + corner * size.xz() * scale;
                positions.push([point.x, height, point.y]);
                colors.push(tone);
            }
        }
        indices.extend(roof.map(|index| first + 4 + index));
        indices.extend(roof_trim.map(|index| first + index));
        indices.extend(walls.map(|index| first + index));
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}
