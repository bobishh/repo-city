//! World-space writing around the City, with a plan view for the overhead map.
use super::*;

pub(super) const DIRECTIONS: usize = 8;
const TEXT_ASPECT: f32 = HEIGHT as f32 / WIDTH as f32;

pub(super) struct Sky {
    center: Vec2,
    front: f32,
    roof: f32,
    radius: f32,
    map_width: f32,
}

impl Sky {
    pub(super) fn over(repo: &Repository) -> Option<Self> {
        let (min, max) = repo
            .districts
            .iter()
            .map(|district| {
                let start = Vec2::from_array(district.position);
                (start, start + Vec2::from_array(district.size))
            })
            .reduce(|(min, max), (start, end)| (min.min(start), max.max(end)))?;
        let extent = max - min;
        let roof = repo
            .files
            .iter()
            .map(|file| listing::block_size(file).y)
            .fold(0., f32::max);
        Some(Self {
            center: (min + max) * 0.5,
            front: min.y,
            roof,
            radius: (extent.length() * 0.92)
                .max(roof * 2.2)
                .clamp(620., SCENE_FAR * 0.32),
            map_width: (extent.max_element() * 0.34).max(145.),
        })
    }

    pub(super) fn faces(&self) -> [Vec<Transform>; 2] {
        let map = self.map_faces();
        std::array::from_fn(|board| {
            (0..DIRECTIONS)
                .map(|side| self.pair(side)[board])
                .chain(std::iter::once(map[board]))
                .collect()
        })
    }

    fn pair(&self, side: usize) -> [Transform; 2] {
        let angle = side as f32 * std::f32::consts::TAU / DIRECTIONS as f32;
        let outward = Vec3::new(angle.sin(), 0., -angle.cos());
        let right = Vec3::new(angle.cos(), 0., angle.sin());
        let outward_center = Vec3::new(self.center.x, 0., self.center.y) + outward * self.radius;
        let widths = [self.radius * 0.41, self.radius * 0.51];
        let gap = self.radius * 0.055;
        let offsets = [-0.5 * (widths[1] + gap), 0.5 * (widths[0] + gap)];
        let look = (outward + Vec3::Y * 0.20).normalize();
        std::array::from_fn(|board| {
            let size = Vec2::new(widths[board], widths[1] * TEXT_ASPECT);
            let altitude = self.roof + self.radius * 0.085 + size.y * 0.5;
            Transform::from_translation(
                outward_center + right * offsets[board] + Vec3::Y * altitude,
            )
            .looking_to(look, Vec3::Y)
            .with_scale(size.extend(1.))
        })
    }

    fn map_faces(&self) -> [Transform; 2] {
        let widths = [self.map_width, self.map_width * 1.24];
        let gap = self.map_width * 0.11;
        let offsets = [-0.5 * (widths[1] + gap), 0.5 * (widths[0] + gap)];
        let altitude = self.roof + self.map_width * 0.16 + 16.;
        std::array::from_fn(|board| {
            let size = Vec2::new(widths[board], widths[board] * TEXT_ASPECT);
            Transform::from_xyz(
                self.center.x + offsets[board],
                altitude,
                self.front - gap - widths[1] * TEXT_ASPECT + size.y * 0.5,
            )
            .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
            .with_scale(size.extend(1.))
        })
    }

    pub(super) fn map_bounds(&self) -> (Vec2, Vec2, f32) {
        let [chat, document] = self.map_faces();
        (
            Vec2::new(
                chat.translation.x - chat.scale.x * 0.5,
                document.translation.z - document.scale.y * 0.5,
            ),
            Vec2::new(
                document.translation.x + document.scale.x * 0.5,
                document.translation.z + document.scale.y * 0.5,
            ),
            chat.translation.y,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    Horizon(usize),
    Map,
}

pub(super) fn select(
    camera: Query<&Transform, PlayerCamera>,
    navigation: Option<Res<city_navigation::Navigation>>,
    mut faces: Query<(&Board, &Transform, &mut Visibility)>,
    mut selected: Local<Option<usize>>,
) {
    let Ok(camera) = camera.single() else { return };
    let map = navigation
        .is_some_and(|nav| nav.overview_level() == Some(city_navigation::Overview::Project));
    let forward = camera.forward().xz().normalize_or_zero();
    if forward != Vec2::ZERO && !map {
        let mut centers = [Vec2::ZERO; DIRECTIONS];
        let mut counts = [0; DIRECTIONS];
        for (board, pose, _) in &faces {
            if let Some(Face::Horizon(side)) = board.sky {
                centers[side] += pose.translation.xz();
                counts[side] += 1;
            }
        }
        let scores = std::array::from_fn::<_, DIRECTIONS, _>(|side| {
            if counts[side] == 0 {
                return -2.;
            }
            (centers[side] / counts[side] as f32 - camera.translation.xz())
                .normalize_or_zero()
                .dot(forward)
        });
        if let Some((side, score)) = scores
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            && selected.is_none_or(|current| *score > scores[current] + 0.025)
        {
            *selected = Some(side);
        }
    }
    for (board, _, mut visibility) in &mut faces {
        let Some(face) = board.sky else { continue };
        let show = match face {
            Face::Map => map,
            Face::Horizon(side) => !map && side == selected.unwrap_or(0),
        };
        let desired = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != desired {
            *visibility = desired;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_writing_covers_each_compass_sector_from_ground_level() {
        let mut repo = repository_picker::empty();
        repo.districts.push(repo_world::District {
            name: "/".into(),
            position: [-400., -250.],
            size: [800., 500.],
        });
        let sky = Sky::over(&repo).unwrap();
        let faces = sky.faces();
        assert_eq!(faces[0].len(), DIRECTIONS + 1);
        assert_eq!(faces[1].len(), DIRECTIONS + 1);
        for (x, z) in [
            (0., 0.),
            (-399., -249.),
            (399., 249.),
            (-399., 249.),
            (399., -249.),
        ] {
            let ground = Vec3::new(x, 2., z);
            for sector in 0..DIRECTIONS {
                let [chat, documents] = sky.pair(sector);
                for face in [chat, documents] {
                    assert!(face.translation.y > 150.);
                    assert!(face.scale.x > 300.);
                    assert!(face.local_z().dot(ground - face.translation) > 0.);
                }
                let midpoint = (chat.translation + documents.translation) * 0.5;
                let view = Transform::from_translation(ground).looking_at(midpoint, Vec3::Y);
                for face in [chat, documents] {
                    let object = view.rotation.inverse() * (face.translation - ground);
                    assert!(object.x.abs() < -object.z * 0.58);
                    assert!(object.y.abs() < -object.z * 0.37);
                }
            }
        }
        for face in sky.map_faces() {
            assert!(face.local_z().dot(Vec3::Y) > 0.999);
        }
    }
}
