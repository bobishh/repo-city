//! Project-map folders derived from the city's non-overlapping district plots.
use std::collections::BTreeMap;

use super::*;

#[derive(Resource, Default)]
pub(super) struct Folders {
    regions: Vec<Region>,
    paths: BTreeMap<String, usize>,
    filtered: bool,
}

pub(super) struct Region {
    pub(super) path: String,
    pub(super) min: Vec2,
    pub(super) max: Vec2,
    pub(super) roof: f32,
    children: Vec<usize>,
    plot: Option<usize>,
}

impl Region {
    fn new(path: String) -> Self {
        Self {
            path,
            min: Vec2::splat(f32::INFINITY),
            max: Vec2::splat(f32::NEG_INFINITY),
            roof: 0.,
            children: Vec::new(),
            plot: None,
        }
    }

    fn include(&mut self, min: Vec2, max: Vec2, roof: f32) {
        self.min = self.min.min(min);
        self.max = self.max.max(max);
        self.roof = self.roof.max(roof);
    }

    fn contains(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmplt(self.max).all()
    }
}

impl Folders {
    fn new(repo: &Repository, filter: &file_facade::ChangesOnly) -> Self {
        let mut map = Self {
            filtered: filter.enabled,
            ..default()
        };
        map.insert("", None);
        let mut roofs = BTreeMap::<&str, f32>::new();
        for file in repo.files.iter().filter(|file| filter.includes(file)) {
            let roof = roofs.entry(file.directory()).or_default();
            *roof = roof.max(listing::block_size(file).y);
        }
        for (index, plot) in repo.districts.iter().enumerate() {
            let Some(&roof) = roofs.get(plot.name.as_str()) else {
                continue;
            };
            let min = Vec2::from_array(plot.position);
            let max = min + Vec2::from_array(plot.size);
            map.regions[0].include(min, max, roof);
            let mut parent = 0;
            if plot.name != "/" {
                for (offset, _) in plot.name.match_indices('/') {
                    let folder = map.insert(&plot.name[..offset], Some(parent));
                    map.regions[folder].include(min, max, roof);
                    parent = folder;
                }
                parent = map.insert(&plot.name, Some(parent));
                map.regions[parent].include(min, max, roof);
            }
            map.regions[parent].plot = Some(index);
        }
        map
    }

    fn insert(&mut self, path: &str, parent: Option<usize>) -> usize {
        if let Some(&index) = self.paths.get(path) {
            return index;
        }
        let index = self.regions.len();
        self.paths.insert(path.to_owned(), index);
        self.regions.push(Region::new(path.to_owned()));
        if let Some(parent) = parent {
            self.regions[parent].children.push(index);
        }
        index
    }

    pub(super) fn region(&self, index: usize) -> Option<&Region> {
        self.regions.get(index)
    }

    fn scope(&self, path: &str) -> Option<&Region> {
        self.regions.get(*self.paths.get(path).unwrap_or(&0))
    }

    pub(super) fn target(
        &self,
        scope: &str,
        point: Vec2,
        repo: &Repository,
    ) -> (Option<usize>, Option<usize>) {
        let Some(scope) = self.scope(scope) else {
            return (None, None);
        };
        for &index in &scope.children {
            let folder = &self.regions[index];
            if folder.contains(point) {
                return if folder.children.is_empty() {
                    (None, folder.plot)
                } else {
                    (Some(index), None)
                };
            }
        }
        let plot = scope.plot.filter(|&index| {
            let district = &repo.districts[index];
            let min = Vec2::from_array(district.position);
            let max = min + Vec2::from_array(district.size);
            point.cmpge(min).all() && point.cmplt(max).all()
        });
        (None, plot)
    }
}

pub(super) fn sync(
    repo: Res<Repo>,
    filter: Res<file_facade::ChangesOnly>,
    mut map: ResMut<Folders>,
) {
    if repo.is_changed() || map.filtered != filter.enabled || map.regions.is_empty() {
        *map = Folders::new(&repo.0, &filter);
    }
}

pub(super) fn draw(
    map: Res<Folders>,
    navigation: Res<city_navigation::Navigation>,
    nearest: Res<Nearest>,
    set: Res<WorldSet>,
    mut gizmos: Gizmos,
) {
    if navigation.overview_level() != Some(city_navigation::Overview::Project)
        || navigation.guides_camera()
    {
        return;
    }
    let Some(scope) = map.scope(navigation.folder_scope()) else {
        return;
    };
    for &index in &scope.children {
        let region = &map.regions[index];
        let margin = if region.children.is_empty() { 0. } else { 4. };
        let min = region.min - Vec2::splat(margin);
        let max = region.max + Vec2::splat(margin);
        let outline = [
            Vec3::new(min.x, 0.5, min.y),
            Vec3::new(max.x, 0.5, min.y),
            Vec3::new(max.x, 0.5, max.y),
            Vec3::new(min.x, 0.5, max.y),
        ];
        let [r, g, b] = set.accent;
        let ink = if nearest.folder == Some(index) {
            Color::srgb(r, g, b)
        } else {
            Color::srgba(r, g, b, 0.46)
        };
        for edge in 0..4 {
            gizmos.line(outline[edge], outline[(edge + 1) % 4], ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_map_drills_into_folders_and_skips_unchanged_plots_when_filtered() {
        let mut repo = repository_picker::empty();
        repo.districts = [
            ("app/api", [0., 0.]),
            ("app/ui", [60., 0.]),
            ("tools", [120., 0.]),
        ]
        .map(|(name, position)| repo_world::District {
            name: name.into(),
            position,
            size: [38., 38.],
        })
        .into();
        for (index, plot) in repo.districts.iter().enumerate() {
            repo.files.push(repo_world::File {
                path: format!("{}/main.rs", plot.name),
                before: None,
                after: None,
                change: if index == 0 {
                    Change::Modified
                } else {
                    Change::Unchanged
                },
                position: plot.position,
            });
        }
        let mut focus = file_facade::ChangesOnly::default();
        let map = Folders::new(&repo, &focus);
        let (group, district) = map.target("", Vec2::new(72., 12.), &repo);
        assert!(district.is_none());
        assert_eq!(map.region(group.unwrap()).unwrap().path, "app");
        assert_eq!(
            map.target("app", Vec2::new(72., 12.), &repo),
            (None, Some(1))
        );
        focus.enabled = true;
        let map = Folders::new(&repo, &focus);
        assert_eq!(map.target("", Vec2::new(72., 12.), &repo), (None, None));
        assert_eq!(
            map.target("app", Vec2::new(12., 12.), &repo),
            (None, Some(0))
        );
    }
}
