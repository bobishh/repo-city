use super::*;
use model::Rect;

pub(in super::super) struct Layout {
    pub viewport: Vec2,
    pub zoom: f32,
    pub pan: Vec2,
    pub top: f32,
    pub text_scale: f32,
    rectangles: Vec<Rect>,
}

impl Layout {
    pub(in super::super) fn new(
        size: Vec2,
        model: &model::Canvas,
        reading: &focus::Reading,
    ) -> Self {
        let top = toolbar_height(size.x);
        let pose = reading.pose(focus::Pose::stored(model));
        Self {
            viewport: Vec2::new(size.x, (size.y - top).max(1.)),
            zoom: pose.zoom,
            pan: Self::clamp(pose.pan),
            top,
            text_scale: reading.text_scale.unwrap_or(model.zoom).clamp(0.85, 1.5),
            rectangles: model
                .tiles
                .iter()
                .map(|tile| reading.rectangle(tile))
                .collect(),
        }
    }

    pub fn pose(&self) -> focus::Pose {
        focus::Pose {
            pan: self.pan,
            zoom: self.zoom,
        }
    }

    #[cfg(test)]
    pub fn fit(&self, rectangles: &[Rect]) -> focus::Pose {
        let Some(first) = rectangles.first() else {
            return self.pose();
        };
        let (min, max) = rectangles
            .iter()
            .fold((first.origin, first.end()), |(min, max), rect| {
                (min.min(rect.origin), max.max(rect.end()))
            });
        let zoom = ((self.viewport - Vec2::splat(24.)).max(Vec2::ONE) / (max - min).max(Vec2::ONE))
            .min_element()
            .clamp(0.025, 1.);
        focus::Pose {
            zoom,
            pan: (min + max) / 2. * zoom - self.viewport / 2.,
        }
    }

    pub fn clamp(pan: Vec2) -> Vec2 {
        pan.clamp(Vec2::splat(-1_000_000.), Vec2::splat(1_000_000.))
    }

    pub fn rect(&self, _tiles: &[model::Tile], index: usize) -> (Vec2, Vec2) {
        let rect = self.rectangles[index];
        (rect.origin * self.zoom - self.pan, rect.size * self.zoom)
    }

    pub fn compact(&self, extent: Vec2) -> bool {
        extent.x < 120. || extent.y < TILE_HEADER + 12.
    }

    pub fn footer(&self, extent: Vec2) -> f32 {
        if extent.y >= 220. { TILE_FOOTER } else { 0. }
    }

    pub(super) fn rows(&self, extent: Vec2) -> usize {
        let visible = ((extent.y - TILE_HEADER - self.footer(extent) - 2.)
            / (17. * self.text_scale))
            .ceil()
            .max(1.) as usize;
        visible.div_ceil(12) * 12
    }

    pub(super) fn link(
        &self,
        tiles: &[model::Tile],
        from: usize,
        to: usize,
    ) -> Option<(Vec2, f32, f32)> {
        let (from, from_size) = self.rect(tiles, from);
        let (to, to_size) = self.rect(tiles, to);
        let start = from + from_size / 2.;
        let end = to + to_size / 2.;
        let delta = end - start;
        if delta.length_squared() < 1. {
            return None;
        }
        let ratio =
            |extent: Vec2| (extent / 2. / delta.abs().max(Vec2::splat(0.001))).min_element();
        let first = ratio(from_size);
        let last = 1. - ratio(to_size);
        (last > first).then(|| {
            let center = start + delta * ((last + first) / 2.);
            (
                center,
                delta.length() * (last - first),
                delta.y.atan2(delta.x),
            )
        })
    }

    fn local(&self, point: Vec2, tiles: &[model::Tile], index: usize) -> (Vec2, Vec2) {
        let (origin, extent) = self.rect(tiles, index);
        (point - origin - Vec2::new(0., self.top), extent)
    }

    pub fn tile_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
        focus: Option<&str>,
    ) -> Option<usize> {
        let view_point = point - Vec2::new(0., self.top);
        if !view_point.cmpge(Vec2::ZERO).all() || !view_point.cmplt(self.viewport).all() {
            return None;
        }
        let contains = |index| {
            let (local, extent) = self.local(point, tiles, index);
            local.cmpge(Vec2::ZERO).all() && local.cmplt(extent).all()
        };
        if let Some(index) = focus.and_then(|path| tiles.iter().position(|tile| tile.path == path))
            && contains(index)
        {
            return Some(index);
        }
        (0..tiles.len()).rev().find(|&index| contains(index))
    }

    pub fn tile_body_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
        focus: Option<&str>,
    ) -> Option<usize> {
        let index = self.tile_at(point, tiles, focus)?;
        let (local, extent) = self.local(point, tiles, index);
        (!self.compact(extent)
            && local.y >= TILE_HEADER
            && local.y < extent.y - self.footer(extent))
        .then_some(index)
    }

    pub fn tile_header_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
        focus: Option<&str>,
    ) -> Option<usize> {
        let index = self.tile_at(point, tiles, focus)?;
        let (local, extent) = self.local(point, tiles, index);
        (self.compact(extent) || local.y < TILE_HEADER).then_some(index)
    }

    pub fn row_at(&self, point: Vec2, tiles: &[model::Tile], index: usize) -> usize {
        ((self.local(point, tiles, index).0.y - TILE_HEADER - 1.) / (17. * self.text_scale)).max(0.)
            as usize
    }

    pub fn divider_at(&self, point: Vec2, tiles: &[model::Tile]) -> Option<(usize, model::Axis)> {
        if self.zoom < 0.42 || point.y < self.top {
            return None;
        }
        let gutter = (GAP * self.zoom).max(7.);
        let tolerance = 4.;
        for (index, tile) in tiles.iter().enumerate() {
            if tile.rect() != Some(self.rectangles[index]) {
                continue;
            }
            let (local, extent) = self.local(point, tiles, index);
            if (-tolerance..=gutter).contains(&(local.x - extent.x))
                && (0. ..extent.y).contains(&local.y)
            {
                return Some((index, model::Axis::Horizontal));
            }
            if (-tolerance..=gutter).contains(&(local.y - extent.y))
                && (tolerance..extent.x - tolerance).contains(&local.x)
            {
                return Some((index, model::Axis::Vertical));
            }
        }
        None
    }

    pub fn visible(&self, tiles: &[model::Tile], index: usize) -> bool {
        let (point, extent) = self.rect(tiles, index);
        point.cmplt(self.viewport).all() && (point + extent).cmpgt(Vec2::ZERO).all()
    }
}

/// Fit the window by allocating both axes to readable previews. Only targets
/// change here. The same presented rectangles animate into and out of the view.
pub(in super::super) fn overview_field(
    rectangles: &mut [Rect],
    metadata: &[bool],
    viewport: Vec2,
    zoom: f32,
) -> Option<focus::Pose> {
    let first = rectangles.first()?;
    let (min, max) = rectangles
        .iter()
        .fold((first.origin, first.end()), |(min, max), rect| {
            (min.min(rect.origin), max.max(rect.end()))
        });
    let origin = (min + max) / 2. - viewport / (2. * zoom);
    let count = rectangles.len();
    let metrics = |rows: usize| {
        let columns = count.div_ceil(rows);
        let grid = Vec2::new(columns as f32, rows as f32);
        let gap = (viewport / ((grid + 1.) * 4.)).min_element().min(GAP);
        let cell = (viewport - (grid + 1.) * gap) / grid;
        ((cell / Vec2::new(350., 155.)).min_element(), gap, cell.y)
    };
    let rows = (1..=count)
        .max_by(|&a, &b| metrics(a).0.total_cmp(&metrics(b).0))
        .unwrap();
    let (_, gap, height) = metrics(rows);
    let mut first = 0;
    for row in 0..rows {
        let columns = count / rows + usize::from(row < count % rows);
        let end = first + columns;
        let usable = viewport.x - (columns + 1) as f32 * gap;
        let ordinary = metadata[first..end].iter().filter(|&&item| !item).count();
        let asset_count = columns - ordinary;
        let asset = (usable / columns as f32).min(250.);
        let text = (usable - asset * asset_count as f32) / ordinary.max(1) as f32;
        let mut x = if ordinary == 0 {
            (viewport.x - asset * columns as f32 - gap * (columns - 1) as f32) / 2.
        } else {
            gap
        };
        let y = gap + row as f32 * (height + gap);
        for index in first..end {
            let extent = if metadata[index] {
                Vec2::new(asset, height.min(85.))
            } else {
                Vec2::new(text, height)
            };
            rectangles[index] = Rect {
                origin: origin + Vec2::new(x, y) / zoom,
                size: extent / zoom,
            };
            x += extent.x + gap;
        }
        first = end;
    }
    Some(focus::Pose {
        zoom,
        pan: (min + max) / 2. * zoom - viewport / 2.,
    })
}

/// Compute resting footprints around the reader. Unaffected tiles keep their
/// coordinates. Every displaced tile keeps its identity and can animate there.
pub(in super::super) fn focus_field(
    rectangles: &mut [Rect],
    focus: usize,
    size: Vec2,
    related: &[usize],
    viewport: Option<(Vec2, f32)>,
) {
    let original = rectangles[focus];
    let center = original.origin + original.size / 2.;
    let reading = Rect {
        origin: center - size / 2.,
        size,
    };
    if reading == original && related.is_empty() && viewport.is_none() {
        return;
    }

    let intersects = |a: Rect, b: Rect| {
        let gap = Vec2::splat(GAP - 0.001);
        a.origin.cmplt(b.end() + gap).all() && b.origin.cmplt(a.end() + gap).all()
    };
    let mut settled = vec![(focus, reading)];
    if let Some((viewport, zoom)) = viewport {
        settled.extend(companions(
            rectangles, focus, reading, related, viewport, zoom,
        ));
    }
    let mut moving = Vec::new();
    for (index, &rect) in rectangles.iter().enumerate() {
        if !settled.iter().any(|&(peer, _)| peer == index)
            && settled
                .iter()
                .any(|&(_, obstacle)| intersects(rect, obstacle))
        {
            moving.push(index);
        }
    }
    moving.sort_by(|&a, &b| {
        let priority = |index: usize| {
            related
                .iter()
                .position(|&item| index == item)
                .unwrap_or(related.len())
        };
        priority(a).cmp(&priority(b)).then_with(|| {
            rectangles[a]
                .origin
                .distance_squared(center)
                .total_cmp(&rectangles[b].origin.distance_squared(center))
        })
    });
    let mut occupied = rectangles
        .iter()
        .copied()
        .enumerate()
        .filter_map(|(i, rect)| {
            (!settled.iter().any(|&(peer, _)| peer == i) && !moving.contains(&i)).then_some(rect)
        })
        .collect::<Vec<_>>();
    for (index, rect) in settled {
        rectangles[index] = rect;
        occupied.push(rect);
    }

    for index in moving {
        let old = rectangles[index];
        let anchored = if related.contains(&index) {
            center - old.size / 2.
        } else {
            old.origin
        };
        let nearest = [0, 1, 2, 3]
            .into_iter()
            .map(|direction| {
                let along = direction / 2;
                let increasing = direction % 2 == 0;
                let advance = |origin: Vec2, obstacle: Rect| {
                    if increasing {
                        origin[along].max(obstacle.end()[along] + GAP)
                    } else {
                        origin[along].min(obstacle.origin[along] - old.size[along] - GAP)
                    }
                };
                let mut candidate = Rect {
                    origin: anchored,
                    size: old.size,
                };
                candidate.origin[along] = advance(candidate.origin, reading);
                while let Some(&obstacle) = occupied
                    .iter()
                    .find(|&&obstacle| intersects(candidate, obstacle))
                {
                    candidate.origin[along] = advance(candidate.origin, obstacle);
                }
                candidate
            })
            .min_by(|left, right| {
                left.origin
                    .distance_squared(old.origin)
                    .total_cmp(&right.origin.distance_squared(old.origin))
            })
            .unwrap();
        rectangles[index] = nearest;
        occupied.push(nearest);
    }
}

fn companions(
    rectangles: &[Rect],
    focus: usize,
    reading: Rect,
    related: &[usize],
    viewport: Vec2,
    zoom: f32,
) -> Vec<(usize, Rect)> {
    let center = reading.origin + reading.size / 2.;
    let mut peers: Vec<_> = (0..rectangles.len())
        .filter(|&index| index != focus)
        .collect();
    peers.sort_by(|&a, &b| {
        let priority = |index: usize| {
            related
                .iter()
                .position(|&peer| index == peer)
                .unwrap_or(related.len())
        };
        let distance = |index: usize| {
            let rect = rectangles[index];
            (rect.origin + rect.size / 2.).distance_squared(center)
        };
        priority(a)
            .cmp(&priority(b))
            .then_with(|| distance(a).total_cmp(&distance(b)))
    });
    peers.truncate(4);
    let gap = GAP.max(12. / zoom);
    let remaining = (viewport - reading.size) / 2. - Vec2::splat(gap * 2.);
    let horizontal = remaining.x * zoom >= 155.;
    let axis = if horizontal { 0 } else { 1 };
    let cross = 1 - axis;
    let minimum = if horizontal { 155. } else { 92. };
    if remaining[axis] * zoom < minimum || peers.is_empty() {
        return Vec::new();
    }

    let doubled = peers.len() > 2;
    let separation = if doubled { viewport[cross] * 0.23 } else { 0. };
    let cross_limit = viewport[cross] * if doubled { 0.42 } else { 0.65 };
    let mut slots = vec![(-1., -separation), (1., -separation)];
    if doubled {
        slots.extend([(-1., separation), (1., separation)]);
    }
    peers
        .into_iter()
        .map(|index| {
            let old = rectangles[index];
            let mut extent = old.size;
            extent[axis] = extent[axis].min(remaining[axis]);
            extent[cross] = extent[cross].min(cross_limit);
            let candidate = |(side, offset): (f32, f32)| {
                let mut position = center;
                position[axis] += side * ((reading.size[axis] + extent[axis]) / 2. + gap);
                position[cross] += offset;
                Rect {
                    origin: position - extent / 2.,
                    size: extent,
                }
            };
            let slot = (0..slots.len())
                .min_by(|&a, &b| {
                    candidate(slots[a])
                        .origin
                        .distance_squared(old.origin)
                        .total_cmp(&candidate(slots[b]).origin.distance_squared(old.origin))
                })
                .unwrap();
            (index, candidate(slots.swap_remove(slot)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_uses_the_window_width_and_leaves_room_for_code() {
        let base = Rect {
            origin: Vec2::ZERO,
            size: Vec2::new(600., 394.),
        };
        let mut field = vec![base; 14];
        let viewport = Vec2::new(2130., 576.);
        let camera = overview_field(&mut field, &[false; 14], viewport, 1.).unwrap();
        let (min, max) = field.iter().fold(
            (Vec2::splat(f32::INFINITY), Vec2::NEG_INFINITY),
            |(min, max), rect| {
                assert!(rect.size.cmpge(Vec2::new(250., 148.)).all());
                (
                    min.min(rect.origin - camera.pan),
                    max.max(rect.end() - camera.pan),
                )
            },
        );
        assert!(min.cmpge(Vec2::ZERO).all() && max.cmple(viewport).all());
        assert!((max - min).x > viewport.x * 0.9);
    }

    #[test]
    fn neighboring_files_move_outward_and_keep_their_readable_sizes() {
        let base = [
            Rect {
                origin: Vec2::new(0., 0.),
                size: Vec2::new(400., 250.),
            },
            Rect {
                origin: Vec2::new(412., 0.),
                size: Vec2::new(400., 250.),
            },
            Rect {
                origin: Vec2::new(850., 0.),
                size: Vec2::new(400., 250.),
            },
        ];
        let mut field = base;
        focus_field(&mut field, 0, Vec2::new(650., 350.), &[], None);
        assert_eq!(field[2], base[2]);
        assert_ne!(field[1].origin, base[1].origin);
        assert_eq!(field[1].size, base[1].size);
        for peer in [field[0], field[2]] {
            assert!(
                (field[1].end() + Vec2::splat(GAP)).cmple(peer.origin).any()
                    || (peer.end() + Vec2::splat(GAP)).cmple(field[1].origin).any()
            );
        }
    }
}
