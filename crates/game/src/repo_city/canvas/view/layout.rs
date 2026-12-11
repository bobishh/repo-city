use super::*;
use model::Rect;

pub(in super::super) struct Layout {
    pub viewport: Vec2,
    pub zoom: f32,
    pub pan: Vec2,
    pub top: f32,
    rectangles: Vec<Rect>,
}

impl Layout {
    pub(in super::super) fn new(
        size: Vec2,
        model: &model::Canvas,
        reading: &focus::Reading,
    ) -> Self {
        let top = toolbar_height(size.x);
        Self {
            viewport: Vec2::new(size.x, (size.y - top).max(1.)),
            zoom: model.zoom,
            pan: Self::clamp(reading.pan(model.pan.into())),
            top,
            rectangles: model
                .tiles
                .iter()
                .map(|tile| reading.rectangle(tile))
                .collect(),
        }
    }

    pub fn pan_to(&self, rect: Rect) -> Vec2 {
        let size = rect.size * self.zoom;
        let inset = ((self.viewport - size) / 2.).max(Vec2::splat(GAP));
        Self::clamp(rect.origin * self.zoom - inset)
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
        let visible = ((extent.y - TILE_HEADER - self.footer(extent) - 2.) / self.row_height())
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
        ((self.local(point, tiles, index).0.y - TILE_HEADER - 1.) / self.row_height()).max(0.)
            as usize
    }

    pub fn code_width(&self, extent: Vec2) -> usize {
        let width = extent.x.min(self.viewport.x - 2. * GAP);
        // Bucket layout during interactive resizing. Leave room for the border and glyph overhang.
        (((width - 4.) / self.zoom - 2. * CODE_INSET).max(1.) as usize / 4) * 4
    }

    pub fn row_height(&self) -> f32 {
        17. * self.zoom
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
) -> Option<Vec2> {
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
        ((cell / Vec2::new(350., 240.)).min_element(), gap, cell.y)
    };
    let rows = (1..=count)
        .max_by(|&a, &b| metrics(a).0.total_cmp(&metrics(b).0))
        .unwrap();
    // Keep source previews readable when the comparison cannot fit in one screen.
    // Extra rows remain on the canvas instead of becoming title-only strips.
    let max_columns = ((viewport.x - GAP) / (280. + GAP)).floor().max(1.) as usize;
    let columns = count.div_ceil(rows).min(max_columns);
    let rows = count.div_ceil(columns);
    let (_, gap, height) = metrics(rows);
    let height = height.max(240.);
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
    Some((min + max) / 2. * zoom - viewport / 2.)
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
                (min.min(rect.origin - camera), max.max(rect.end() - camera))
            },
        );
        assert!(min.cmpge(Vec2::ZERO).all() && max.cmple(viewport).all());
        assert!((max - min).x > viewport.x * 0.9);
    }
    #[test]
    fn large_comparisons_keep_readable_panes_beyond_the_first_screen() {
        let base = Rect {
            origin: Vec2::ZERO,
            size: Vec2::new(600., 394.),
        };
        let viewport = Vec2::new(1280., 720.);
        let mut field = vec![base; 200];
        let pan = overview_field(&mut field, &[false; 200], viewport, 1.).unwrap();
        for rect in &field {
            assert!(rect.size.cmpge(Vec2::new(280., 240.)).all());
        }
        assert!((field[0].origin - pan).cmpge(Vec2::ZERO).all());
        assert!(field.last().unwrap().end().y - pan.y > viewport.y);
        assert!((field[0].end().x - pan.x) <= viewport.x);
    }
}
