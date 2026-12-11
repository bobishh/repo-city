//! The City gives active construction sessions their own physical characters.
use crate::{
    Repo,
    feature_construction::{self, Construction, SiteAction, SiteRole},
    file_facade, listing,
};
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};

pub(crate) fn install(app: &mut App) {
    app.add_systems(Startup, load_models).add_systems(
        Update,
        (
            sync_crew.after(feature_construction::update),
            (animate_joints, animate_gear, animate_eye).after(sync_crew),
        ),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Foreman,
    Monitor,
    Painter,
}

impl Model {
    fn for_role(role: SiteRole) -> Self {
        match role {
            SiteRole::Foreman => Self::Foreman,
            SiteRole::Worker(index) if index % 2 == 0 => Self::Painter,
            SiteRole::Worker(_) => Self::Monitor,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Foreman => "Foreman robot",
            Self::Monitor => "Monitor robot",
            Self::Painter => "Painter robot",
        }
    }
}

#[repr(usize)]
#[derive(Clone, Copy)]
enum Paint {
    Midnight,
    Cream,
    Peach,
    Coral,
    Cherry,
    Turquoise,
    Violet,
    Gold,
    Glass,
    CyanLight,
    AmberLight,
}

#[derive(Resource)]
struct Models {
    block: Handle<Mesh>,
    round: Handle<Mesh>,
    wheel: Handle<Mesh>,
    materials: [Handle<StandardMaterial>; 11],
}

fn load_models(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let colors = [
        (0x19, 0x20, 0x37),
        (0xf9, 0xe7, 0xcd),
        (0xf4, 0xb9, 0xa2),
        (0xff, 0x65, 0x78),
        (0xe8, 0x35, 0x57),
        (0x30, 0xcf, 0xbe),
        (0x7d, 0x54, 0xab),
        (0xff, 0xc2, 0x47),
        (0x0d, 0x14, 0x28),
        (0x89, 0xff, 0xec),
        (0xff, 0xe0, 0x73),
    ];
    let materials = std::array::from_fn(|index| {
        let (r, g, b) = colors[index];
        let color = Color::srgb_u8(r, g, b);
        let lit = index >= Paint::CyanLight as usize;
        materials.add(StandardMaterial {
            base_color: color,
            emissive: if lit {
                color.to_linear() * 2.4
            } else {
                LinearRgba::BLACK
            },
            metallic: if index == Paint::Glass as usize {
                0.6
            } else {
                0.15
            },
            perceptual_roughness: if index == Paint::Glass as usize {
                0.25
            } else {
                0.52
            },
            ..default()
        })
    });
    commands.insert_resource(Models {
        block: meshes.add(Cuboid::from_size(Vec3::ONE)),
        wheel: meshes.add(Torus::new(0.45, 0.53)),
        round: meshes.add(Sphere::new(0.5).mesh().ico(2).expect("robot shell mesh")),
        materials,
    });
}

struct Section {
    at: Vec3,
    dimensions: Vec3,
    paint: Paint,
    round: bool,
    twist: f32,
}

fn part(at: [f32; 3], dimensions: [f32; 3], paint: Paint) -> Section {
    Section {
        at: at.into(),
        dimensions: dimensions.into(),
        paint,
        round: false,
        twist: 0.,
    }
}

impl Section {
    fn dome(mut self) -> Self {
        self.round = true;
        self
    }
    fn angle(mut self, radians: f32) -> Self {
        self.twist = radians;
        self
    }

    fn transform(&self) -> Transform {
        Transform::from_translation(self.at)
            .with_scale(self.dimensions)
            .with_rotation(Quat::from_rotation_z(self.twist))
    }
}

#[derive(Component)]
struct Joint {
    rest: Transform,
    swing: f32,
    phase: f32,
    arm: bool,
}

fn add_part(parent: &mut ChildSpawnerCommands, models: &Models, part: Section) {
    parent.spawn((
        Mesh3d(if part.round {
            models.round.clone()
        } else {
            models.block.clone()
        }),
        MeshMaterial3d(models.materials[part.paint as usize].clone()),
        part.transform(),
    ));
}

fn shell(parent: &mut ChildSpawnerCommands, models: &Models, model: Model) {
    use Paint::*;
    let parts = match model {
        Model::Foreman => vec![
            part([0., 1.89, 0.], [1.50, 0.61, 0.93], Midnight),
            part([0., 2.64, 0.], [1.98, 1.34, 1.10], Turquoise),
            part([-0.40, 2.64, 0.58], [0.56, 1.24, 0.09], Coral).angle(0.63),
            part([0.58, 2.74, 0.59], [0.34, 0.14, 0.08], Gold),
            part([0., 2.09, 0.17], [1.69, 0.19, 1.05], Midnight),
            part([0., 2.09, 0.72], [0.39, 0.26, 0.09], Gold),
            part([0., 3.38, 0.], [0.70, 0.25, 0.61], Midnight),
            part([0., 3.86, 0.06], [1.53, 1.06, 1.10], Peach).dome(),
            part([0., 3.89, 0.55], [1.14, 0.31, 0.16], Glass),
            part([-0.32, 3.91, 0.64], [0.29, 0.10, 0.06], AmberLight).angle(-0.15),
            part([0.32, 3.91, 0.64], [0.29, 0.10, 0.06], AmberLight).angle(0.15),
            part([0., 4.25, 0.08], [1.71, 0.68, 1.22], Cherry).dome(),
            part([0., 4.13, 0.30], [1.86, 0.15, 1.42], Coral).dome(),
        ],
        Model::Monitor => vec![
            part([0., 1.37, 0.], [0.82, 0.39, 0.69], Midnight),
            part([0., 1.86, 0.], [1.09, 0.78, 0.72], Violet),
            part([0., 1.90, 0.39], [0.82, 0.33, 0.09], Turquoise),
            part([0., 1.84, -0.46], [0.78, 0.80, 0.28], Gold),
            part([0., 2.36, 0.], [0.38, 0.25, 0.37], Midnight),
            part([0., 2.84, 0.10], [1.28, 1.03, 0.86], Cream),
            part([0., 2.84, 0.57], [1.07, 0.77, 0.09], Glass),
            part([0., 2.86, 0.63], [0.56, 0.57, 0.14], Turquoise).dome(),
            part([0., 2.86, 0.70], [0.32, 0.33, 0.10], CyanLight).dome(),
            part([0., 3.39, 0.09], [1.45, 0.18, 1.0], Gold),
            part([-0.37, 3.54, 0.04], [0.06, 0.32, 0.06], Midnight).angle(0.23),
            part([-0.41, 3.72, 0.04], [0.19, 0.19, 0.19], AmberLight).dome(),
        ],
        Model::Painter => vec![
            part([0., 1.91, 0.], [0.86, 0.42, 0.67], Violet),
            part([0., 2.59, 0.], [1.22, 1.23, 0.75], Coral),
            part([0., 2.81, 0.40], [0.13, 0.78, 0.08], Midnight),
            part([-0.30, 2.66, 0.42], [0.26, 0.24, 0.07], Turquoise).angle(0.41),
            part([0.30, 2.83, 0.42], [0.28, 0.23, 0.07], Violet).angle(-0.53),
            part([0., 2.57, -0.49], [0.39, 0.88, 0.30], Turquoise).dome(),
            part([0., 3.30, 0.], [0.37, 0.29, 0.39], Midnight),
            part([0., 3.76, 0.04], [0.97, 0.83, 0.78], Peach),
            part([0., 3.66, 0.45], [0.58, 0.32, 0.22], Cream),
            part([0., 3.88, 0.49], [0.94, 0.27, 0.13], Glass),
            part([0., 3.89, 0.57], [0.61, 0.082, 0.05], CyanLight),
            part([0., 4.22, 0.03], [1.09, 0.54, 0.95], Gold).dome(),
            part([0., 4.14, 0.14], [1.23, 0.14, 1.07], Gold).dome(),
        ],
    };
    for section in parts {
        add_part(parent, models, section);
    }
    for side in [-1., 1.] {
        let (hip, shoulder, length, armor, boot, sleeve) = match model {
            Model::Foreman => (0.50, 1.13, 1.52, Peach, Midnight, Cream),
            Model::Monitor => (0.30, 0.68, 1.23, Cream, Gold, Turquoise),
            Model::Painter => (0.31, 0.73, 1.77, Peach, Turquoise, Coral),
        };
        let width = if model == Model::Foreman { 0.65 } else { 0.32 };
        let rest = Transform::from_xyz(hip * side, length, 0.);
        parent
            .spawn((
                rest,
                Joint {
                    rest,
                    swing: 0.13 * side,
                    phase: side,
                    arm: false,
                },
            ))
            .with_children(|leg| {
                add_part(
                    leg,
                    models,
                    part([0., -length / 2., 0.], [width, length - 0.24, 0.53], armor),
                );
                add_part(
                    leg,
                    models,
                    part(
                        [0., -length * 0.53, 0.],
                        [width + 0.10, 0.32, 0.63],
                        Midnight,
                    )
                    .dome(),
                );
                add_part(
                    leg,
                    models,
                    part([0., -length + 0.17, 0.20], [width + 0.23, 0.36, 0.94], boot),
                );
            });
        let rest = Transform::from_xyz(
            shoulder * side,
            if model == Model::Monitor { 2.04 } else { 2.98 },
            0.,
        );
        parent
            .spawn((
                rest,
                Joint {
                    rest,
                    swing: -0.16 * side,
                    phase: side,
                    arm: true,
                },
            ))
            .with_children(|arm| {
                add_part(
                    arm,
                    models,
                    part([0., -0.13, 0.], [width + 0.21, 0.57, 0.64], sleeve).dome(),
                );
                add_part(
                    arm,
                    models,
                    part([0.19 * side, -0.61, 0.06], [width, 0.71, 0.44], armor).angle(0.27 * side),
                );
                add_part(
                    arm,
                    models,
                    part(
                        [0.27 * side, -0.92, 0.16],
                        [width + 0.06, 0.37, 0.47],
                        Midnight,
                    )
                    .dome(),
                );
            });
    }
}

#[derive(Component)]
struct AtWork {
    path: String,
    anchor: Vec3,
    action: SiteAction,
    model: Model,
    arrived: f32,
}

#[derive(Component)]
struct Gear {
    action: Option<SiteAction>,
    mounted: bool,
    rest: Transform,
    hammer: bool,
}

#[derive(Component)]
struct Pupil;

const PUPIL: Vec3 = Vec3::new(0.045, 2.88, 0.75);

fn prop(
    parent: &mut ChildSpawnerCommands,
    name: &'static str,
    action: Option<SiteAction>,
    location: Vec3,
    mounted: bool,
    hammer: bool,
    parts: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let rest = Transform::from_translation(location);
    parent
        .spawn((
            Name::new(name),
            rest,
            Visibility::Hidden,
            Gear {
                action,
                mounted,
                rest,
                hammer,
            },
        ))
        .with_children(parts);
}

fn strut(
    parent: &mut ChildSpawnerCommands,
    models: &Models,
    a: Vec3,
    b: Vec3,
    width: f32,
    paint: Paint,
) {
    let direction = b - a;
    parent.spawn((
        Mesh3d(models.block.clone()),
        MeshMaterial3d(models.materials[paint as usize].clone()),
        Transform::from_translation((a + b) * 0.5)
            .with_rotation(Quat::from_rotation_arc(Vec3::Y, direction.normalize()))
            .with_scale(Vec3::new(width, direction.length(), width)),
    ));
}

fn equipment(parent: &mut ChildSpawnerCommands, models: &Models, model: Model) {
    use Paint::*;
    if model == Model::Foreman {
        prop(
            parent,
            "Foreman checklist",
            Some(SiteAction::Review),
            Vec3::new(0.1, 2.55, 1.0),
            false,
            false,
            |card| {
                add_part(
                    card,
                    models,
                    part([0., 0., 0.], [1.32, 0.89, 0.11], Turquoise),
                );
                add_part(
                    card,
                    models,
                    part([0., 0., 0.066], [1.18, 0.75, 0.035], Glass),
                );
                add_part(
                    card,
                    models,
                    part([0., 0.39, 0.09], [0.43, 0.11, 0.10], Gold),
                );
                for row in [-0.20, 0., 0.20] {
                    add_part(
                        card,
                        models,
                        part([-0.41, row, 0.10], [0.12, 0.10, 0.03], Gold),
                    );
                    add_part(
                        card,
                        models,
                        part([0.10, row, 0.10], [0.70, 0.042, 0.03], CyanLight),
                    );
                }
            },
        );
        return;
    }
    let height = if model == Model::Monitor { 1.62 } else { 2.20 };
    prop(
        parent,
        "Source scanner",
        Some(SiteAction::Scan),
        Vec3::new(0.60, height, 1.17),
        false,
        false,
        |scanner| {
            add_part(
                scanner,
                models,
                part([0., 0., 0.], [0.32, 0.35, 0.59], Midnight),
            );
            add_part(
                scanner,
                models,
                part([0., 0., 0.32], [0.23, 0.17, 0.05], CyanLight),
            );
        },
    );
    prop(
        parent,
        "Worker terminal",
        Some(SiteAction::Command),
        Vec3::new(0., height - 0.30, 0.95),
        false,
        false,
        |terminal| {
            add_part(
                terminal,
                models,
                part([0., 0.26, 0.], [1.24, 0.70, 0.12], Violet),
            );
            add_part(
                terminal,
                models,
                part([0., 0.26, 0.076], [1.12, 0.57, 0.05], Glass),
            );
            for (row, width) in [(0.41, 0.82), (0.25, 0.62), (0.09, 0.42)] {
                add_part(
                    terminal,
                    models,
                    part(
                        [-0.42 + width / 2., row, 0.11],
                        [width, 0.056, 0.03],
                        AmberLight,
                    ),
                );
            }
            add_part(
                terminal,
                models,
                part([0., -0.09, 0.21], [1.26, 0.09, 0.54], Midnight),
            );
        },
    );
    if model == Model::Monitor {
        let pupil = part(PUPIL.to_array(), [0.13, 0.15, 0.06], Glass).dome();
        parent.spawn((
            Pupil,
            Name::new("Monitor pupil"),
            pupil.transform(),
            Mesh3d(models.round.clone()),
            MeshMaterial3d(models.materials[Glass as usize].clone()),
        ));
        prop(
            parent,
            "Facade crutch",
            None,
            Vec3::ZERO,
            true,
            false,
            |object| {
                let bottom = Vec3::new(-0.49, 0.05, 0.16);
                let upper = [Vec3::new(0.19, 2.38, 0.16), Vec3::new(0.77, 2.38, 0.16)];
                let join = Vec3::new(-0.20, 0.83, 0.16);
                strut(object, models, bottom, join, 0.12, Cream);
                for (index, point) in upper.into_iter().enumerate() {
                    let rail = Vec3::new(index as f32 * 0.45 - 0.10, 1.40, 0.16);
                    strut(object, models, join, rail, 0.12, Cream);
                    strut(object, models, rail, point, 0.12, Cream);
                }
                strut(object, models, upper[0], upper[1], 0.19, Midnight);
                strut(
                    object,
                    models,
                    Vec3::new(-0.10, 1.40, 0.17),
                    Vec3::new(0.35, 1.40, 0.17),
                    0.16,
                    Midnight,
                );
                add_part(
                    object,
                    models,
                    part([-0.49, 0.10, 0.16], [0.19, 0.20, 0.19], Midnight),
                );
                add_part(
                    object,
                    models,
                    part([0.18, 1.40, 0.055], [0.61, 0.11, 0.20], Gold),
                );
            },
        );
        prop(
            parent,
            "Worker hammer",
            Some(SiteAction::Edit),
            Vec3::new(0.48, height, 0.92),
            false,
            true,
            |hammer| {
                add_part(
                    hammer,
                    models,
                    part([0., 0.27, 0.], [0.14, 0.65, 0.14], Peach),
                );
                add_part(
                    hammer,
                    models,
                    part([0., 0.62, 0.02], [0.54, 0.24, 0.29], Midnight),
                );
                add_part(
                    hammer,
                    models,
                    part([0.25, 0.62, 0.02], [0.13, 0.25, 0.30], Gold),
                );
            },
        );
    } else {
        prop(
            parent,
            "Facade bicycle",
            None,
            Vec3::ZERO,
            true,
            false,
            |object| {
                let rear = Vec3::new(-1.03, 0.73, 0.16);
                let front = Vec3::new(1.03, 0.73, 0.16);
                let crank = Vec3::new(-0.31, 0.70, 0.16);
                let saddle = Vec3::new(-0.62, 1.57, 0.16);
                let steering = Vec3::new(0.61, 1.62, 0.16);
                for hub in [rear, front] {
                    object.spawn((
                        Mesh3d(models.wheel.clone()),
                        MeshMaterial3d(models.materials[Midnight as usize].clone()),
                        Transform::from_translation(hub)
                            .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
                    ));
                    for angle in [0_f32, 1.05, 2.10] {
                        let radius = Vec3::new(angle.cos(), angle.sin(), 0.) * 0.47;
                        strut(object, models, hub - radius, hub + radius, 0.026, Cream);
                    }
                }
                for (a, b) in [
                    (rear, saddle),
                    (rear, crank),
                    (crank, saddle),
                    (crank, steering),
                    (steering, saddle),
                    (steering, front),
                ] {
                    strut(object, models, a, b, 0.081, Coral);
                }
                strut(
                    object,
                    models,
                    steering,
                    Vec3::new(0.59, 1.91, 0.16),
                    0.068,
                    Cream,
                );
                strut(
                    object,
                    models,
                    Vec3::new(0.58, 1.90, 0.14),
                    Vec3::new(0.88, 1.94, 0.28),
                    0.075,
                    Midnight,
                );
                add_part(
                    object,
                    models,
                    part([-0.65, 1.65, 0.16], [0.37, 0.11, 0.22], Midnight),
                );
                add_part(
                    object,
                    models,
                    part([-0.30, 0.69, 0.23], [0.28, 0.28, 0.12], Gold).dome(),
                );
                add_part(
                    object,
                    models,
                    part([0.62, 1.62, 0.045], [0.24, 0.20, 0.16], Gold),
                );
            },
        );
        prop(
            parent,
            "Welder power unit",
            Some(SiteAction::Edit),
            Vec3::new(1.05, 0., 0.84),
            true,
            false,
            |welder| {
                add_part(
                    welder,
                    models,
                    part([0., 0.29, 0.], [0.83, 0.62, 0.55], Gold),
                );
                add_part(
                    welder,
                    models,
                    part([0., 0.29, 0.29], [0.74, 0.44, 0.10], Turquoise),
                );
                for row in [0.17, 0.27, 0.37] {
                    add_part(
                        welder,
                        models,
                        part([-0.16, row, 0.35], [0.32, 0.04, 0.025], Midnight),
                    );
                }
                add_part(
                    welder,
                    models,
                    part([0.24, 0.39, 0.36], [0.10, 0.09, 0.06], CyanLight),
                );
                add_part(
                    welder,
                    models,
                    part([0., 0.70, 0.], [0.29, 0.12, 0.10], Midnight),
                );
            },
        );
        prop(
            parent,
            "Facade editor",
            Some(SiteAction::Edit),
            Vec3::new(0.53, height, 0.94),
            false,
            false,
            |torch| {
                add_part(
                    torch,
                    models,
                    part([0., 0., 0.], [0.27, 0.39, 0.28], Midnight),
                );
                strut(
                    torch,
                    models,
                    Vec3::new(0., 0.12, 0.04),
                    Vec3::new(0.10, 0.16, 0.44),
                    0.10,
                    Gold,
                );
                add_part(
                    torch,
                    models,
                    part([0.10, 0.16, 0.46], [0.14, 0.13, 0.12], CyanLight),
                );
            },
        );
    }
}

#[derive(Default)]
struct Crew(HashMap<String, Entity>);

fn sync_crew(
    mut commands: Commands,
    mut crew: Local<Crew>,
    models: Res<Models>,
    state: Res<Construction>,
    repo: Res<Repo>,
    changes: Res<file_facade::ChangesOnly>,
    time: Res<Time>,
    mut poses: Query<(&mut Transform, &mut AtWork)>,
) {
    let observed = state.site_activity(&repo.0);
    let mut present = HashSet::new();
    let mut places = HashMap::<&str, usize>::new();
    for activity in &observed {
        let Some(file) = repo
            .0
            .files
            .iter()
            .find(|file| file.path == activity.path && changes.includes(file))
        else {
            continue;
        };
        let place = places.entry(&activity.path).or_default();
        let model = Model::for_role(activity.role);
        let (pose, anchor) = site_pose(file, *place, model);
        *place += 1;
        present.insert(activity.id.as_str());
        if let Some(&entity) = crew.0.get(&activity.id)
            && let Ok((mut transform, mut work)) = poses.get_mut(entity)
        {
            if work.path != activity.path {
                *transform = pose;
                work.path.clone_from(&activity.path);
                work.arrived = time.elapsed_secs();
            } else {
                let fraction = 1. - (-12. * time.delta_secs()).exp();
                transform.translation = transform.translation.lerp(pose.translation, fraction);
                transform.rotation = transform.rotation.slerp(pose.rotation, fraction);
            }
            work.anchor = anchor;
            work.action = activity.action;
            continue;
        }
        let entity = commands
            .spawn((
                Name::new(model.name()),
                pose,
                Visibility::default(),
                AtWork {
                    path: activity.path.clone(),
                    anchor,
                    action: activity.action,
                    model,
                    arrived: time.elapsed_secs(),
                },
            ))
            .with_children(|parent| {
                shell(parent, &models, model);
                equipment(parent, &models, model);
            })
            .id();
        crew.0.insert(activity.id.clone(), entity);
    }
    crew.0.retain(|id, entity| {
        if present.contains(id.as_str()) {
            return true;
        }
        commands.entity(*entity).despawn();
        false
    });
}

fn site_pose(file: &repo_world::File, place: usize, model: Model) -> (Transform, Vec3) {
    let size = listing::block_size(file);
    let [x, z] = file.position;
    let face = z + size.z / 2.;
    let offset = [-4.6, -1.5, 2.2, 4.7][place % 4];
    let clearance = if place % 4 == 3 { 2.9 } else { 1.22 };
    let yaw = if model == Model::Foreman { 0.12 } else { 1.48 };
    let pose = Transform::from_xyz(x + offset, 0.13, face + clearance)
        .with_rotation(Quat::from_rotation_y(yaw));
    (
        pose,
        Vec3::new(
            x + offset + if model == Model::Painter { 1.38 } else { 1.0 },
            0.12,
            face + 0.13,
        ),
    )
}

fn animate_joints(
    time: Res<Time>,
    crew: Query<&AtWork>,
    mut joints: Query<(&Joint, &ChildOf, &mut Transform)>,
) {
    let now = time.elapsed_secs();
    for (joint, parent, mut transform) in &mut joints {
        let Ok(work) = crew.get(parent.parent()) else {
            continue;
        };
        let pose = if joint.arm {
            match work.action {
                SiteAction::Review => -0.86 + (now * 4. + joint.phase).sin() * 0.13,
                SiteAction::Scan => -0.96 + (now * 2.5).sin() * 0.15,
                SiteAction::Command => -0.91 + (now * 11. + joint.phase * 1.4).sin() * 0.14,
                SiteAction::Edit if work.model == Model::Monitor && joint.phase > 0. => {
                    -0.96 + strike(now) * 0.68
                }
                SiteAction::Edit => -1.12 + (now * 4.).sin() * 0.15,
                SiteAction::Idle => (now * 1.8 + joint.phase).sin() * joint.swing * 0.24,
            }
        } else {
            (now * 1.8 + joint.phase).sin() * joint.swing * 0.20
        };
        let inward = if joint.arm && work.action == SiteAction::Review {
            -0.36 * joint.phase
        } else {
            0.
        };
        *transform = joint
            .rest
            .with_rotation(Quat::from_rotation_z(inward) * Quat::from_rotation_x(pose));
    }
}

fn strike(now: f32) -> f32 {
    (now * 3.2).rem_euclid(1.).powf(0.46)
}

fn animate_gear(
    time: Res<Time>,
    crew: Query<(&AtWork, &Transform)>,
    mut gear: Query<(&Gear, &ChildOf, &mut Transform, &mut Visibility), Without<AtWork>>,
    mut effects: Gizmos,
) {
    let now = time.elapsed_secs();
    for (gear, parent, mut transform, mut visibility) in &mut gear {
        let Ok((work, pose)) = crew.get(parent.parent()) else {
            continue;
        };
        *visibility = if gear.action.is_none_or(|action| action == work.action) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        *transform = if gear.mounted {
            Transform::from_translation(
                pose.rotation.inverse() * (work.anchor + gear.rest.translation - pose.translation),
            )
            .with_rotation(pose.rotation.inverse())
        } else if gear.hammer {
            let swing = strike(now);
            let inverse = pose.rotation.inverse();
            let rotation = Quat::from_rotation_x(-0.88 * swing);
            let contact = work.anchor + Vec3::new(0.20, 1.40, 0.24);
            let head =
                inverse * (contact + Vec3::new(-0.39, 0.58, 0.33) * swing - pose.translation);
            Transform::from_translation(head - rotation * Vec3::new(0., 0.62, 0.02))
                .with_rotation(rotation)
        } else {
            gear.rest
        };
    }
    for (work, pose) in &crew {
        let age = now - work.arrived;
        if age < 0.32 {
            let tint = Color::srgba(0.35, 1., 0.92, (1. - age / 0.32) * 0.9);
            let root = pose.translation;
            effects.linestrip(
                [
                    root - Vec3::X * 0.78,
                    root + Vec3::Y * (3.4 - age * 4.),
                    root + Vec3::X * 0.78,
                ],
                tint,
            );
        }
        match (work.action, work.model) {
            (SiteAction::Scan, _) => {
                let beam = Color::srgba(0.32, 1., 0.91, 0.8);
                let stripe = work.anchor + Vec3::new(0., 0.31 + (now * 2.8).sin() * 0.23, 0.21);
                let scanner = pose.transform_point(Vec3::new(
                    0.60,
                    if work.model == Model::Monitor {
                        1.62
                    } else {
                        2.20
                    },
                    1.47,
                ));
                effects.line(scanner, stripe, beam);
                effects.line(stripe - Vec3::X * 0.78, stripe + Vec3::X * 0.78, beam);
            }
            (SiteAction::Edit, Model::Painter) => {
                let point = work.anchor + Vec3::new(0.61 + (now * 8.).sin() * 0.11, 1.62, 0.25);
                let torch = pose.transform_point(Vec3::new(0.62, 2.22, 1.40));
                let socket = work.anchor + Vec3::new(1.29, 0.24, 1.20);
                effects.linestrip(
                    [torch, torch - Vec3::Y * 1.05, socket],
                    Color::srgb(0.70, 0.28, 0.58),
                );
                effects.line(torch, point, Color::srgb(0.52, 1., 0.95));
                sparks(&mut effects, point, now, Color::srgb(1., 0.70, 0.34));
            }
            (SiteAction::Edit, Model::Monitor) if strike(now) < 0.36 => {
                sparks(
                    &mut effects,
                    work.anchor + Vec3::new(0.20, 1.40, 0.24),
                    now,
                    Color::srgb(1., 0.48, 0.35),
                );
            }
            _ => {}
        }
    }
}

fn sparks(effects: &mut Gizmos, center: Vec3, now: f32, color: Color) {
    for ray in 0..7 {
        let time = (now * 8. + ray as f32 * 0.38).fract();
        let angle = ray as f32 * 2.39;
        let direction = Vec3::new(angle.cos(), angle.sin() * 0.70 + 0.38, 0.60);
        effects.line(
            center + direction * time * 0.36,
            center + direction * (time * 0.36 + 0.09),
            color,
        );
    }
}

fn animate_eye(
    time: Res<Time>,
    crew: Query<&AtWork>,
    mut eyes: Query<(&ChildOf, &mut Transform), With<Pupil>>,
) {
    let now = time.elapsed_secs();
    for (parent, mut eye) in &mut eyes {
        let Ok(work) = crew.get(parent.parent()) else {
            continue;
        };
        let offset = match work.action {
            SiteAction::Scan => Vec3::new((now * 2.2).sin() * 0.10, (now * 2.8).sin() * 0.085, 0.),
            SiteAction::Command => Vec3::new((now * 4.8).sin() * 0.075, -0.09, 0.),
            SiteAction::Edit => Vec3::new(0.075, -0.045 + strike(now) * 0.07, 0.),
            _ => Vec3::new((now * 1.35).sin() * 0.054, 0., 0.),
        };
        eye.translation = eye
            .translation
            .lerp(PUPIL + offset, 1. - (-17. * time.delta_secs()).exp());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crew_stands_in_front_of_the_facade_and_mounts_workpieces_on_it() {
        let file = repo_world::File {
            path: "site.rs".into(),
            before: None,
            after: None,
            change: repo_world::Change::Added,
            position: [18., 23.],
        };
        let roles = [SiteRole::Foreman, SiteRole::Worker(1), SiteRole::Worker(2)];
        let models = roles.map(Model::for_role);
        assert_eq!(
            models.map(Model::name),
            ["Foreman robot", "Monitor robot", "Painter robot"]
        );
        let facade = file.position[1] + listing::block_size(&file).z / 2.;
        for (index, model) in models.into_iter().enumerate() {
            let (body, workpiece) = site_pose(&file, index, model);
            assert!(body.translation.y < listing::block_size(&file).y);
            assert!(body.translation.z > workpiece.z);
            assert!(workpiece.z > facade && workpiece.z - facade < 0.15);
        }
    }
}
