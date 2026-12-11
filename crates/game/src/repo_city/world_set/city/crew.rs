//! The City gives active construction sessions their own physical characters.
use crate::{
    Repo,
    feature_construction::{self, Construction, SiteRole},
    file_facade, listing,
};
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};

pub(crate) fn install(app: &mut App) {
    app.add_systems(Startup, load_models).add_systems(
        Update,
        (
            sync_crew.after(feature_construction::update),
            animate_joints.after(sync_crew),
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
            part([0.05, 2.88, 0.75], [0.13, 0.15, 0.06], Glass).dome(),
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
                if model == Model::Painter && side > 0. {
                    add_part(
                        arm,
                        models,
                        part([0.30, -0.95, 0.44], [0.27, 0.42, 0.29], Turquoise),
                    );
                    add_part(
                        arm,
                        models,
                        part([0.30, -0.75, 0.44], [0.22, 0.11, 0.22], CyanLight),
                    );
                }
            });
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
    mut poses: Query<&mut Transform>,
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
        let pose = site_pose(file, *place, time.elapsed_secs());
        *place += 1;
        present.insert(activity.id.as_str());
        if let Some(&entity) = crew.0.get(&activity.id)
            && let Ok(mut transform) = poses.get_mut(entity)
        {
            let distance = transform.translation.distance(pose.translation);
            let alpha = if distance > 12. {
                1.
            } else {
                1. - (-12. * time.delta_secs()).exp()
            };
            transform.translation = transform.translation.lerp(pose.translation, alpha);
            transform.rotation = transform.rotation.slerp(pose.rotation, alpha);
            continue;
        }
        let model = Model::for_role(activity.role);
        let entity = commands
            .spawn((Name::new(model.name()), pose, Visibility::default()))
            .with_children(|parent| shell(parent, &models, model))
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

fn site_pose(file: &repo_world::File, place: usize, now: f32) -> Transform {
    let size = listing::block_size(file);
    let [x, z] = file.position;
    let stride = now * 2.0 + place as f32 * 0.65;
    let offset = [-3.25, 0., 3.25, 0.][place % 4];
    let row = if place % 4 == 3 { -2.6 } else { 1.5 };
    Transform::from_xyz(
        x + offset + stride.sin() * 0.24,
        size.y + 0.10,
        z + row + stride.cos() * 0.23,
    )
    .with_rotation(Quat::from_rotation_y(stride.cos() * 0.19))
}

fn animate_joints(time: Res<Time>, mut joints: Query<(&Joint, &mut Transform)>) {
    for (joint, mut transform) in &mut joints {
        let stride = (time.elapsed_secs() * 5.2 + joint.phase).sin();
        *transform = joint
            .rest
            .with_rotation(Quat::from_rotation_x(joint.swing * stride));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_distinct_crew_models_stay_on_the_same_roof_and_move() {
        let file = repo_world::File {
            path: "site.rs".into(),
            before: None,
            after: None,
            change: repo_world::Change::Added,
            position: [18., 23.],
        };
        let roles = [SiteRole::Foreman, SiteRole::Worker(1), SiteRole::Worker(2)];
        let names = roles.map(|role| Model::for_role(role).name());
        assert_eq!(names, ["Foreman robot", "Monitor robot", "Painter robot"]);
        let poses = [0, 1, 2].map(|index| site_pose(&file, index, 0.));
        for (index, pose) in poses.iter().enumerate() {
            assert!(pose.translation.y > listing::block_size(&file).y);
            assert!((pose.translation.x - file.position[0]).abs() < listing::WIDTH / 2.);
            assert_ne!(pose.translation, site_pose(&file, index, 1.).translation);
        }
        assert!(
            poses
                .windows(2)
                .all(|pair| pair[0].translation.distance(pair[1].translation) > 2.8)
        );
    }
}
