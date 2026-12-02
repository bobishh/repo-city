//! Saved import edges and the route through their endpoints.
use repo_world::links::connection::{Edge, Saved, Stop};

use super::*;

const STORAGE: &str = "connections";

#[derive(Resource, Default)]
pub(super) struct Connections {
    scope: Option<String>,
    saved: Saved,
    version: u64,
    storage_error: Option<String>,
    recovery: bool,
    route: Vec<Stop>,
    current: Option<usize>,
    destination: Option<review_notes::Destination>,
    pub(super) city: bool,
    unfilter: bool,
    close_tablet: bool,
    pub(super) aimed: Vec<Edge>,
    ray_mark: Option<[Vec3; 2]>,
    road: Option<(usize, usize)>,
}

impl Connections {
    pub(super) fn saved(&self) -> &Saved {
        &self.saved
    }
    pub(super) fn version(&self) -> u64 {
        self.version
    }
    pub(super) fn status(&self) -> Option<&str> {
        self.storage_error.as_deref()
    }

    fn save(&mut self, next: Saved) -> bool {
        if self.recovery {
            return false;
        }
        let Some(scope) = &self.scope else {
            return false;
        };
        let result = serde_json::to_string(&next)
            .map_err(|error| error.to_string())
            .and_then(|value| private_storage::write(STORAGE, scope, &value));
        if let Err(error) = result {
            self.storage_error = Some(error);
            self.version = self.version.wrapping_add(1);
            return false;
        }
        self.saved = next;
        self.route.clear();
        self.current = None;
        self.storage_error = None;
        self.version = self.version.wrapping_add(1);
        true
    }

    pub(super) fn set(&mut self, edges: Vec<Edge>, saved: bool) -> bool {
        let mut next = self.saved.clone();
        let mut changed = false;
        for edge in edges {
            changed |= next.set(edge, saved);
        }
        changed && self.save(next)
    }

    pub(super) fn show_city(&mut self) {
        self.city = true;
        self.unfilter = true;
        self.close_tablet = true;
        self.version = self.version.wrapping_add(1);
    }

    pub(super) fn take_city_request(&mut self) -> bool {
        std::mem::take(&mut self.close_tablet)
    }

    fn start_route(&mut self, repo: &Repository, file: &str, before: bool) {
        self.route = self.saved.route(Some(file), before);
        self.route.extend(self.saved.route(None, !before));
        self.route
            .retain(|stop| exists(repo, &stop.at.path, self.saved.edges()[stop.edge].before));
        self.current = self
            .route
            .first()
            .filter(|stop| stop.at.path == file && self.saved.edges()[stop.edge].before == before)
            .map(|_| 0);
    }

    pub(super) fn visit(&mut self, repo: &Repository, index: usize) -> bool {
        let Some(edge) = self.saved.edges().get(index) else {
            return false;
        };
        if !exists(repo, &edge.to.path, edge.before) {
            return false;
        }
        let at = edge.to.clone();
        let from = edge.from.path.clone();
        let before = edge.before;
        self.start_route(repo, &from, before);
        self.current = self
            .route
            .iter()
            .position(|stop| stop.edge == index && stop.at == at);
        self.destination = Some(review_notes::Destination {
            revision: repo.revision.clone(),
            anchor: review_notes::Anchor {
                path: at.path,
                before,
                start: at.line,
                end: at.line,
            },
        });
        true
    }

    pub(super) fn step(
        &mut self,
        repo: &Repository,
        direction: isize,
        file: &str,
        before: bool,
    ) -> bool {
        if self.route.is_empty() {
            self.start_route(repo, file, before);
        }
        let next = match self.current {
            None if direction > 0 => Some(0),
            None => self.route.len().checked_sub(1),
            Some(index) => index.checked_add_signed(direction),
        };
        let Some((index, stop)) =
            next.and_then(|index| self.route.get(index).map(|stop| (index, stop)))
        else {
            return false;
        };
        self.current = Some(index);
        self.destination = Some(review_notes::Destination {
            revision: repo.revision.clone(),
            anchor: review_notes::Anchor {
                path: stop.at.path.clone(),
                before: self.saved.edges()[stop.edge].before,
                start: stop.at.line,
                end: stop.at.line,
            },
        });
        true
    }

    pub(super) fn take_destination(&mut self) -> Option<review_notes::Destination> {
        self.destination.take()
    }

    pub(super) fn position(&self) -> Option<(usize, usize)> {
        self.current.map(|current| (current + 1, self.route.len()))
    }

    pub(super) fn active_edge(&self) -> Option<&Edge> {
        let stop = self.route.get(self.current?)?;
        self.saved.edges().get(stop.edge)
    }
}

fn exists(repo: &Repository, path: &str, before: bool) -> bool {
    repo.files
        .binary_search_by(|file| file.path.as_str().cmp(path))
        .ok()
        .is_some_and(|index| {
            let file = &repo.files[index];
            if before {
                file.before.is_some()
            } else {
                file.after.is_some()
            }
        })
}

pub(super) fn sync(
    repo: Res<Repo>,
    links: Res<file_links::Links>,
    mut seen: Local<Option<u64>>,
    mut connections: ResMut<Connections>,
) {
    let changed = repo.is_changed() || connections.scope.is_none();
    if changed {
        let scope = if repo.0.is_worktree() {
            format!("worktree:{:?}", repo.0.root)
        } else {
            progress::comparison_scope(&repo.0)
        };
        let key = format!("repo-city-connections-v1:{scope}");
        if connections.scope.as_ref() != Some(&key) {
            let loaded = private_storage::read(STORAGE, &key).and_then(|value| {
                value
                    .map(|value| {
                        serde_json::from_str::<Saved>(&value).map_err(|error| error.to_string())
                    })
                    .transpose()
                    .map(Option::unwrap_or_default)
            });
            let (saved, storage_error) = match loaded {
                Ok(saved) => (saved, None),
                Err(error) => (Saved::default(), Some(error)),
            };
            *connections = Connections {
                saved,
                scope: Some(key),
                recovery: storage_error.is_some(),
                storage_error,
                version: connections.version.wrapping_add(1),
                ..default()
            };
        }
    }
    if seen.replace(links.version()) != Some(links.version())
        && let Some((file, before)) = links.inspected()
    {
        let mut next = connections.saved.clone();
        if next.update_locations(file, before) {
            connections.save(next);
        }
    }
}

pub(super) fn shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    repo: Res<Repo>,
    explorer: Res<Explorer>,
    navigation: Res<city_navigation::Navigation>,
    mut connections: ResMut<Connections>,
) {
    if keys.just_pressed(KeyCode::Escape) && (connections.current.is_some() || connections.city) {
        connections.current = None;
        connections.route.clear();
        connections.destination = None;
        connections.city = false;
        connections.version = connections.version.wrapping_add(1);
        return;
    }
    let direction = isize::from(keys.just_pressed(KeyCode::Period))
        - isize::from(keys.just_pressed(KeyCode::Comma));
    if direction == 0
        || navigation.guides_camera()
        || keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
        ])
    {
        return;
    }
    if let Some(file) = repo.0.files.get(explorer.selected) {
        connections.step(&repo.0, direction, &file.path, explorer.before);
    }
}

pub(super) fn show_saved(
    mut connections: ResMut<Connections>,
    mut filter: ResMut<file_facade::ChangesOnly>,
) {
    if std::mem::take(&mut connections.unfilter) {
        filter.enabled = false;
    }
}

pub(super) fn target(
    repo: Res<Repo>,
    explorer: Res<Explorer>,
    listing: Res<listing::Listing>,
    links: Res<file_links::Links>,
    nearest: Res<Nearest>,
    camera: Query<(&Camera, &Transform, &Pilot), PlayerCamera>,
    roads: Query<&file_links::Road>,
    menu: Res<city_menu::Menu>,
    mut connections: ResMut<Connections>,
    #[cfg(target_arch = "wasm32")] touch: Res<browser_touch::Touch>,
) {
    if menu.is_open() {
        return;
    }
    connections.aimed.clear();
    connections.ray_mark = None;
    connections.road = None;
    let (Some((point, _)), Ok((projection, pose, pilot))) = (nearest.screen, camera.single())
    else {
        return;
    };
    #[cfg(target_arch = "wasm32")]
    let captured = pilot.captured && touch.context.is_none();
    #[cfg(not(target_arch = "wasm32"))]
    let captured = pilot.captured;
    let sight = if captured {
        (pose.translation, *pose.forward())
    } else {
        if let Ok(ray) = projection.viewport_to_world(&GlobalTransform::from(*pose), point) {
            (ray.origin, *ray.direction)
        } else {
            (pose.translation, *pose.forward())
        }
    };
    let (origin, direction) = sight;
    if let Some(file) = repo.0.files.get(explorer.selected)
        && direction.y.abs() < 0.999
        && nearest
            .file
            .is_some_and(|aim| aim.index == explorer.selected)
        && let Some((line, before, mark)) = listing.connection_target(
            &explorer,
            file,
            &Transform::from_translation(origin).looking_to(direction, Vec3::Y),
        )
    {
        let edges = links.at_line(&file.path, before, line);
        if !edges.is_empty() {
            connections.aimed = edges;
            connections.ray_mark = Some(mark);
            return;
        }
    }
    if direction.y >= -0.01 {
        return;
    }
    let distance = (0.055 - origin.y) / direction.y;
    if !(0. ..=nearest.file_distance).contains(&distance) {
        return;
    }
    let hit = origin + direction * distance;
    let tolerance = (distance * 0.005).clamp(0.65, 3.2);
    let closest = roads
        .iter()
        .filter_map(|road| {
            let along = road.end - road.start;
            let fraction = (hit - road.start).dot(along) / along.length_squared();
            let distance = hit.distance_squared(road.start + along * fraction.clamp(0., 1.));
            (distance <= tolerance * tolerance).then_some((distance, road.pair))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let Some((_, pair)) = closest else { return };
    let Some((a, b)) = repo.0.files.get(pair.0).zip(repo.0.files.get(pair.1)) else {
        return;
    };
    let (a, b) = (&a.path, &b.path);
    let hits = |edge: &Edge| {
        edge.before == explorer.before
            && ((edge.from.path == *a && edge.to.path == *b)
                || (edge.from.path == *b && edge.to.path == *a))
    };
    let mut edges = links.discovered_edges().filter(hits).collect::<Vec<_>>();
    for edge in connections.saved.edges().iter().filter(|edge| hits(edge)) {
        if !edges.iter().any(|other| {
            other.from.path == edge.from.path
                && other.import == edge.import
                && other.symbol == edge.symbol
        }) {
            edges.push(edge.clone());
        }
    }
    if !edges.is_empty() {
        connections.aimed = edges;
        connections.road = Some(pair);
    }
}

pub(super) fn highlight(
    repo: Res<Repo>,
    connections: Res<Connections>,
    roads: Query<&file_links::Road>,
    mut gizmos: Gizmos,
) {
    let color = Color::srgb(0.59, 1., 0.82);
    if let Some([start, end]) = connections.ray_mark {
        gizmos.line(start, end, color);
    }
    let Some(edge) = connections
        .aimed
        .first()
        .or_else(|| connections.active_edge())
    else {
        return;
    };
    if let Some(pair) = connections.road {
        for road in roads.iter().filter(|road| road.pair == pair) {
            gizmos.line(
                road.start + Vec3::Y * 0.17,
                road.end + Vec3::Y * 0.17,
                color,
            );
        }
    }
    for path in [&edge.from.path, &edge.to.path] {
        let Ok(index) = repo.0.files.binary_search_by(|file| file.path.cmp(path)) else {
            continue;
        };
        let file = &repo.0.files[index];
        let size = listing::block_size(file);
        let [x, z] = file.position;
        let pivot = Vec3::new(x, size.y + 0.08, z);
        let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
        for index in 0..4 {
            let point =
                |[x, z]: [f32; 2]| pivot + Vec3::new(x * size.x * 0.51, 0., z * size.z * 0.51);
            gizmos.line(
                point(corners[index]),
                point(corners[(index + 1) % 4]),
                color,
            );
        }
    }
}

pub(super) fn hint(connections: &Connections) -> Option<String> {
    if let Some((position, total)) = connections.position() {
        Some(format!("Connections {position}/{total} · , / ."))
    } else {
        connections
            .city
            .then(|| "Saved connections · , / . · Esc to leave".into())
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = repoCity, js_name = takeConnectionAction)]
    fn take_action() -> String;
    #[wasm_bindgen(js_namespace = repoCity, js_name = connectionsPanel)]
    fn browser_panel(value: &str);
    #[wasm_bindgen(js_namespace = repoCity, js_name = closeConnectionsTablet)]
    fn close_tablet();
}

#[cfg(target_arch = "wasm32")]
pub(super) fn browser(
    repo: Res<Repo>,
    links: Res<file_links::Links>,
    mut commands: Commands,
    mut connections: ResMut<Connections>,
    mut last: Local<Option<(u64, u64, Option<(usize, usize)>)>>,
) {
    #[derive(serde::Deserialize)]
    #[serde(tag = "action", content = "index", rename_all = "snake_case")]
    enum Action {
        Canvas,
        City,
        Visit(usize),
        Follow(usize),
        Remove(usize),
        Toggle(usize),
    }

    if let Ok(action) = serde_json::from_str::<Action>(&take_action()) {
        match action {
            Action::Canvas => canvas::open(&mut commands, canvas::Open::Connections),
            Action::City => connections.show_city(),
            Action::Visit(index) => {
                if connections.visit(&repo.0, index) {
                    close_tablet();
                }
            }
            Action::Follow(index) => {
                // Use the ordinary resolved-link flight. It shares the saved route's landing rules.
                if let Some(edge) = links.edge(index) {
                    connections.destination = Some(review_notes::Destination {
                        revision: repo.0.revision.clone(),
                        anchor: review_notes::Anchor {
                            path: edge.to.path,
                            before: edge.before,
                            start: edge.to.line,
                            end: edge.to.line,
                        },
                    });
                    close_tablet();
                }
            }
            Action::Remove(index) => {
                if let Some(edge) = connections.saved().edges().get(index).cloned() {
                    connections.set(vec![edge], false);
                }
            }
            Action::Toggle(index) => {
                if let Some(edge) = links.edge(index) {
                    let saved = !connections.saved().contains(&edge);
                    connections.set(vec![edge], saved);
                }
            }
        }
    }
    if connections.take_city_request() {
        close_tablet();
    }
    let position = connections.position();
    let version = (links.version(), connections.version(), position);
    if last.replace(version) != Some(version) {
        use serde_json::json;
        let resolved = links.file().map(|file| file.links.iter().enumerate().map(|(index, link)| {
            let edge = links.edge(index);
            let saved = edge.as_ref().is_some_and(|edge| connections.saved().contains(edge));
            json!({ "index": index, "edge": edge, "saved": saved, "reason": link.reason, "import": link.import, "line": link.line, "package": link.package })
        }).collect::<Vec<_>>()).unwrap_or_default();
        browser_panel(
            &json!({
                "saved": connections.saved().edges(),
                "resolved": resolved,
                "path": links.file().map(|file| &file.path),
                "status": connections.status().unwrap_or_else(|| links.status()),
                "position": position,
            })
            .to_string(),
        );
    }
}
