use crate::*;
use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
};
use std::collections::{BTreeMap, BTreeSet};

const GIT_GREEN: Color = Color::srgb_u8(51, 230, 148);
const TASK_PALETTE: [Color; 12] = [
    Color::srgb_u8(109, 255, 164),
    Color::srgb_u8(199, 248, 102),
    Color::srgb_u8(94, 238, 224),
    Color::srgb_u8(141, 206, 255),
    Color::srgb_u8(191, 170, 255),
    Color::srgb_u8(255, 172, 214),
    Color::srgb_u8(255, 182, 136),
    Color::srgb_u8(252, 224, 123),
    Color::srgb_u8(161, 248, 120),
    Color::srgb_u8(155, 255, 208),
    Color::srgb_u8(111, 212, 246),
    Color::srgb_u8(218, 243, 163),
];
pub(crate) const WALL_ALPHA: f32 = 0.085;

pub(crate) fn task_color(task: usize) -> Color {
    TASK_PALETTE.get(task).copied().unwrap_or(GIT_GREEN)
}

#[derive(Default, Resource)]
pub(crate) struct FileTasks {
    assignments: BTreeMap<String, usize>,
    dirty: BTreeSet<usize>,
}

impl FileTasks {
    pub(crate) fn get(&self, file: &repo_world::File) -> Option<usize> {
        self.assignments.get(&file.path).copied()
    }

    pub(crate) fn affects(&self, range: std::ops::Range<usize>) -> bool {
        self.dirty.range(range).next().is_some()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn sync_tasks(
    state: Res<feature_construction::Construction>,
    repo: Res<Repo>,
    mut tasks: ResMut<FileTasks>,
    mut previous: Local<Option<(u64, u64)>>,
) {
    let edits = state.file_tasks(&repo.0);
    let version = edits.as_ref().map(|(version, _)| *version);
    if *previous == version && !repo.is_changed() {
        return;
    }
    *previous = version;
    let assignments: BTreeMap<_, _> = edits
        .into_iter()
        .flat_map(|(_, edits)| edits)
        .filter_map(|(path, edit)| {
            let index = repo
                .0
                .files
                .binary_search_by(|file| file.path.as_str().cmp(path))
                .ok()?;
            edit.matches(&repo.0.files[index])
                .then(|| (path.clone(), edit.task))
        })
        .collect();
    if tasks.assignments == assignments {
        return;
    }
    let dirty = tasks
        .assignments
        .keys()
        .chain(assignments.keys())
        .filter(|path| tasks.assignments.get(*path) != assignments.get(*path))
        .filter_map(|path| {
            repo.0
                .files
                .binary_search_by(|file| file.path.as_str().cmp(path))
                .ok()
        })
        .collect();
    *tasks = FileTasks { assignments, dirty };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tint {
    Git,
    Task(usize),
}

impl Tint {
    pub(crate) fn for_file(file: &repo_world::File, tasks: &FileTasks) -> Option<Self> {
        matches!(file.change, Change::Added | Change::Modified)
            .then(|| tasks.get(file).map_or(Self::Git, Self::Task))
    }

    pub(crate) fn color(self) -> Color {
        match self {
            Self::Git => GIT_GREEN,
            Self::Task(task) => task_color(task),
        }
    }

    fn material_index(self) -> usize {
        match self {
            Self::Task(task) if task < TASK_PALETTE.len() => task,
            _ => TASK_PALETTE.len(),
        }
    }
}

#[derive(Component)]
pub(crate) struct HighlightWall {
    edge: bool,
}

#[derive(Default)]
pub(crate) struct HighlightAssets {
    meshes: Option<(Handle<Mesh>, Handle<Mesh>)>,
    materials: Vec<(Handle<StandardMaterial>, Handle<StandardMaterial>)>,
}

impl HighlightAssets {
    fn prepare(&mut self, meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>) {
        if self.meshes.is_some() {
            return;
        }
        self.meshes = Some((
            meshes.add(Cuboid::from_size(Vec3::ONE)),
            meshes.add(edges()),
        ));
        self.materials = TASK_PALETTE
            .into_iter()
            .chain([GIT_GREEN])
            .map(|color| {
                let fill = materials.add(StandardMaterial {
                    base_color: color.with_alpha(WALL_ALPHA),
                    alpha_mode: AlphaMode::Blend,
                    unlit: true,
                    ..default()
                });
                let edge = materials.add(StandardMaterial {
                    base_color: color,
                    unlit: true,
                    cull_mode: None,
                    ..default()
                });
                (fill, edge)
            })
            .collect();
    }
}

pub(crate) fn draw_streamed(
    mut commands: Commands,
    repo: Res<Repo>,
    set: Res<WorldSet>,
    tasks: Res<FileTasks>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut assets: Local<HighlightAssets>,
    facades: Query<(Entity, Ref<Facade>, Option<&Children>)>,
    mut walls: Query<(&HighlightWall, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if set.representation != "facades" {
        return;
    }
    for (building, facade, children) in &facades {
        if !facade.is_added() && !tasks.is_changed() {
            continue;
        }
        let Some(file) = repo.0.files.get(facade.index) else {
            continue;
        };
        let Some(tint) = Tint::for_file(file, &tasks) else {
            continue;
        };
        assets.prepare(&mut meshes, &mut materials);
        let (fill, edge) = &assets.materials[tint.material_index()];
        let mut attached = false;
        for child in children.into_iter().flat_map(|children| children.iter()) {
            if let Ok((wall, mut material)) = walls.get_mut(child) {
                material.set_if_neq(MeshMaterial3d(if wall.edge {
                    edge.clone()
                } else {
                    fill.clone()
                }));
                attached = true;
            }
        }
        if attached {
            continue;
        }
        let (fill_mesh, edge_mesh) = assets.meshes.as_ref().expect("highlight meshes");
        let size = listing::block_size(file);
        // The tint sits beyond all three readable tile planes. The border writes
        // depth and stays visible while source tiles fade in.
        let offset = 2. * (listing::PANEL_OFFSET + 0.012);
        let scale = Vec3::new(1. + offset / size.x, 1., 1. + offset / size.z);
        commands.entity(building).with_children(|parent| {
            for (mesh, material, edge) in [(fill_mesh, fill, false), (edge_mesh, edge, true)] {
                parent.spawn((
                    HighlightWall { edge },
                    bevy::light::NotShadowCaster,
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    Transform::from_scale(if edge {
                        scale + Vec3::new(0.001, 0., 0.001)
                    } else {
                        // Keep the fill roof above the opaque roof across all building heights.
                        scale.with_y(1. + 0.028 / size.y)
                    }),
                ));
            }
        });
    }
}

fn edges() -> Mesh {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for normal in [Vec3::X, Vec3::Z, Vec3::NEG_X, Vec3::NEG_Z] {
        let right = Vec3::Y.cross(normal);
        for (min, max) in [(-0.5, -0.482), (0.482, 0.5)] {
            let first = positions.len() as u32;
            for (x, y) in [(min, -0.5), (max, -0.5), (max, 0.5), (min, 0.5)] {
                positions.push((normal * 0.5 + right * x + Vec3::Y * y).to_array());
                normals.push(normal.to_array());
            }
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_tint_survives_the_transition_to_a_readable_wall_and_tracks_its_task() {
        let mut repo = repository_picker::empty();
        repo.files.push(repo_world::File {
            path: "edited.rs".into(),
            before: None,
            after: None,
            change: Change::Modified,
            position: [0., 0.],
        });
        let mut app = App::new();
        app.insert_resource(Repo(repo))
            .insert_resource(WorldSet::load(None).unwrap())
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<FileTasks>()
            .add_systems(Update, draw_streamed);
        let building = app
            .world_mut()
            .spawn((Facade { index: 0 }, Transform::default()))
            .id();
        app.update();

        let world = app.world();
        let children = world.get::<Children>(building).unwrap();
        let [fill, edge] = [children[0], children[1]];
        assert!(world.get::<Transform>(fill).unwrap().scale.y > 1.);
        let color = |world: &World, part| {
            let handle = world.get::<MeshMaterial3d<StandardMaterial>>(part).unwrap();
            world
                .resource::<Assets<StandardMaterial>>()
                .get(&handle.0)
                .unwrap()
                .base_color
        };
        assert_eq!(color(world, fill), GIT_GREEN.with_alpha(WALL_ALPHA));
        assert_eq!(color(world, edge), GIT_GREEN);

        // The facade renderer replaces its body material when detailed tiles appear.
        let neutral = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        app.world_mut()
            .entity_mut(building)
            .insert(MeshMaterial3d(neutral));
        app.update();
        assert_eq!(color(app.world(), edge), GIT_GREEN);
        app.world_mut()
            .resource_mut::<FileTasks>()
            .assignments
            .insert("edited.rs".into(), 1);
        app.update();
        assert_eq!(color(app.world(), edge), task_color(1));
        assert_eq!(
            color(app.world(), fill),
            task_color(1).with_alpha(WALL_ALPHA)
        );
    }
}
