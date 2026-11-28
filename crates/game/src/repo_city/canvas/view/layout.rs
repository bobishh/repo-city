use super::*;

pub(in super::super) struct Layout {
    pub(in super::super) viewport: Vec2,
    pub(in super::super) zoom: f32,
    pub(in super::super) pan: Vec2,
    pub(in super::super) top: f32,
    overview: Option<Vec<(Vec2, Vec2)>>,
    reading: Vec<(usize, Vec2, Vec2)>,
    links_ready: bool,
    text_zoom: Option<f32>,
}

impl Layout {
    pub(in super::super) fn new(size: Vec2, model: &model::Canvas) -> Self {
        Self::for_view(size, model, false)
    }

    pub(in super::super) fn for_view(size: Vec2, model: &model::Canvas, overview: bool) -> Self {
        let top = toolbar_height(size.x);
        let viewport = Vec2::new(size.x, (size.y - top).max(1.));
        if overview {
            return Self::overview(viewport, top, model.tiles.len());
        }
        Self {
            viewport,
            zoom: model.zoom,
            pan: Self::clamp(Vec2::from_array(model.pan)),
            top,
            overview: None,
            reading: Vec::new(),
            links_ready: false,
            text_zoom: None,
        }
    }

    fn overview(viewport: Vec2, top: f32, count: usize) -> Self {
        let metrics = |rows: usize| {
            let columns = count.max(1).div_ceil(rows);
            let grid = Vec2::new(columns as f32, rows as f32);
            let gap = (viewport / ((grid + 1.) * 3.)).min_element().min(10.);
            let cell = (viewport - (grid + 1.) * gap) / grid;
            let scale = (cell / Vec2::new(370., 144.)).min_element();
            (scale, gap, cell.y)
        };
        let rows = (1..=count.max(1))
            .max_by(|&left, &right| metrics(left).0.total_cmp(&metrics(right).0))
            .unwrap_or(1);
        let (scale, gap, height) = metrics(rows);
        let mut tiles = Vec::with_capacity(count);
        for row in 0..rows {
            let columns = count / rows + usize::from(row < count % rows);
            if columns == 0 {
                break;
            }
            let width = (viewport.x - gap * (columns + 1) as f32) / columns as f32;
            let y = gap + row as f32 * (height + gap);
            tiles.extend((0..columns).map(|column| {
                let x = gap + column as f32 * (width + gap);
                (Vec2::new(x, y), Vec2::new(width, height))
            }));
        }
        Self {
            viewport,
            zoom: scale.clamp(0.01, 1.25),
            pan: Vec2::ZERO,
            top,
            overview: Some(tiles),
            reading: Vec::new(),
            links_ready: false,
            text_zoom: None,
        }
    }

    pub(in super::super) fn clamp(pan: Vec2) -> Vec2 {
        pan.clamp(Vec2::splat(-1_000_000.), Vec2::splat(1_000_000.))
    }

    pub(in super::super) fn rect(&self, tiles: &[model::Tile], index: usize) -> (Vec2, Vec2) {
        if let Some(overview) = &self.overview {
            return overview[index];
        }
        if let Some(&(_, origin, size)) = self.reading.iter().find(|&&(pane, _, _)| pane == index) {
            return (origin - self.pan, size);
        }
        let rect = tiles[index].rect().expect("placed canvas pane");
        (rect.origin * self.zoom - self.pan, rect.size * self.zoom)
    }

    pub(in super::super) fn expand(
        &mut self,
        tiles: &[model::Tile],
        path: &str,
        related: &[String],
        progress: f32,
        text_zoom: Option<f32>,
    ) {
        let Some(index) = tiles.iter().position(|tile| tile.path == path) else {
            return;
        };
        let (origin, extent) = self.rect(tiles, index);
        let center = origin + self.pan + extent / 2.;
        let reading = (self.viewport * Vec2::new(0.74, 0.80)).max(extent + Vec2::new(88., 72.));
        self.reading.push((index, center - reading / 2., reading));

        let mut directions = [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y];
        if self.viewport.x < self.viewport.y {
            directions.rotate_left(2);
        }
        for (path, direction) in related.iter().zip(directions) {
            let Some(neighbor) = tiles.iter().position(|tile| &tile.path == path) else {
                continue;
            };
            let (origin, extent) = self.rect(tiles, neighbor);
            let offset = direction * ((reading + extent) / 2. + Vec2::splat(24.));
            let target = center + offset - extent / 2.;
            let eased = progress * progress * (3. - 2. * progress);
            self.reading
                .push((neighbor, (origin + self.pan).lerp(target, eased), extent));
        }
        self.links_ready = progress >= 1.;
        self.text_zoom = text_zoom;
    }

    pub(in super::super) fn expanded(&self, index: usize) -> bool {
        self.reading
            .first()
            .is_some_and(|&(pane, _, _)| pane == index)
    }

    pub(super) fn text_zoom(&self, index: usize) -> f32 {
        if self.expanded(index) {
            self.text_zoom.unwrap_or(self.zoom)
        } else {
            self.zoom
        }
    }

    pub(super) fn compact(&self, index: usize, extent: Vec2) -> bool {
        !self.expanded(index)
            && (self.overview.is_some()
                || self.zoom < 0.42
                || extent.y < TILE_HEADER + TILE_FOOTER + 18.)
    }

    pub(super) fn links(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        self.reading
            .iter()
            .skip(1)
            .take(if self.links_ready { 4 } else { 0 })
            .map(|&(_, origin, size)| {
                let (_, source, extent) = self.reading[0];
                let center = source + extent / 2.;
                let delta = origin + size / 2. - center;
                let axis = if delta.x.abs() > delta.y.abs() {
                    Vec2::X
                } else {
                    Vec2::Y
                };
                let direction = axis * delta.dot(axis).signum();
                let start = center + direction * extent / 2.;
                let end = start + direction * 24.;
                (
                    start.min(end) - self.pan - Vec2::ONE,
                    (end - start).abs() + Vec2::splat(2.),
                )
            })
    }

    pub(in super::super) fn center(&self, tiles: &[model::Tile], index: usize) -> Vec2 {
        let (origin, extent) = self.rect(tiles, index);
        Self::clamp(self.pan + origin + (extent - self.viewport) / 2.)
    }

    pub(in super::super) fn reveal(&self, tiles: &[model::Tile], index: usize) -> Vec2 {
        let (position, extent) = self.rect(tiles, index);
        let start = position + self.pan;
        let end = start + (extent - self.viewport).min(Vec2::ZERO);
        Self::clamp(self.pan.clamp(end, start))
    }

    fn local(&self, point: Vec2, tiles: &[model::Tile], index: usize) -> (Vec2, Vec2) {
        let (origin, extent) = self.rect(tiles, index);
        (point - origin - Vec2::new(0., self.top), extent)
    }

    pub(in super::super) fn tile_at(&self, point: Vec2, tiles: &[model::Tile]) -> Option<usize> {
        let view_point = point - Vec2::new(0., self.top);
        if !view_point.cmpge(Vec2::ZERO).all() || !view_point.cmplt(self.viewport).all() {
            return None;
        }
        (0..tiles.len()).find(|&index| {
            let (local, extent) = self.local(point, tiles, index);
            local.cmpge(Vec2::ZERO).all() && local.cmplt(extent).all() && self.visible(tiles, index)
        })
    }

    pub(in super::super) fn tile_body_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
    ) -> Option<usize> {
        let index = self.tile_at(point, tiles)?;
        let (local, extent) = self.local(point, tiles, index);
        ((!self.compact(index, extent))
            && local.y >= TILE_HEADER
            && local.y < extent.y - TILE_FOOTER)
            .then_some(index)
    }

    pub(in super::super) fn tile_header_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
    ) -> Option<usize> {
        let index = self.tile_at(point, tiles)?;
        let (local, extent) = self.local(point, tiles, index);
        (self.compact(index, extent) || local.y < TILE_HEADER).then_some(index)
    }

    pub(in super::super) fn row_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
        index: usize,
    ) -> usize {
        ((self.local(point, tiles, index).0.y - TILE_HEADER - 1.) / (17. * self.text_zoom(index)))
            .max(0.) as usize
    }

    pub(in super::super) fn divider_at(
        &self,
        point: Vec2,
        tiles: &[model::Tile],
    ) -> Option<(usize, model::Axis)> {
        if self.zoom < 0.42 || point.y < self.top || !self.reading.is_empty() {
            return None;
        }
        let gutter = (GAP * self.zoom).max(7.);
        let tolerance = 4.;
        for index in 0..tiles.len() {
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

    pub(in super::super) fn visible(&self, tiles: &[model::Tile], index: usize) -> bool {
        let (point, extent) = self.rect(tiles, index);
        let compare_with = if self.reading.iter().any(|&(pane, _, _)| pane == index) {
            &self.reading[..1]
        } else {
            self.reading.as_slice()
        };
        point.cmplt(self.viewport).all()
            && (point + extent).cmpgt(Vec2::ZERO).all()
            && compare_with.iter().all(|&(pane, origin, size)| {
                let other = origin - self.pan;
                pane == index
                    || !((point + extent).cmpgt(other).all() && (other + size).cmpgt(point).all())
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_uses_both_dimensions_without_clipping_tiles() {
        let columns = |viewport| {
            let layout = Layout::overview(viewport, 44., 25);
            let tiles = layout.overview.unwrap();
            let first_row = tiles[0].0.y;
            let mut area = 0.;
            for &(position, size) in &tiles {
                area += size.x * size.y;
                assert!(position.cmpge(Vec2::ZERO).all());
                assert!((position + size).cmple(viewport + Vec2::splat(0.01)).all());
            }
            assert!(area / (viewport.x * viewport.y) > 0.84);
            let (last, size) = tiles[24];
            assert!((last + size).abs_diff_eq(viewport - tiles[0].0.x, 0.01));
            tiles
                .iter()
                .take_while(|(origin, _)| origin.y == first_row)
                .count()
        };
        assert!(columns(Vec2::new(1900., 720.)) > columns(Vec2::new(760., 1150.)));
    }
}
