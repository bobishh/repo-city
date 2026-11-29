//! Durable pane rectangles. Window dimensions seed a new layout once.
use bevy::math::{Vec2, Vec4, Vec4Swizzles};

use super::{Canvas, Tile};

pub(in super::super) const GAP: f32 = 12.;
pub(in super::super) const MIN_PANE: Vec2 = Vec2::new(280., 175.);
const MAX_PANE: f32 = 2400.;
const DEFAULT_HEIGHT: f32 = 394.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Rect {
    pub origin: Vec2,
    pub size: Vec2,
}

impl Rect {
    pub fn end(self) -> Vec2 {
        self.origin + self.size
    }

    pub fn vector(self) -> Vec4 {
        self.origin.extend(self.size.x).extend(self.size.y)
    }

    pub fn from_vector(value: Vec4) -> Self {
        Self {
            origin: value.xy(),
            size: value.zw(),
        }
    }
}

#[derive(Clone, Copy)]
pub(in super::super) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub fn along(self) -> usize {
        match self {
            Self::Horizontal => 0,
            Self::Vertical => 1,
        }
    }

    pub fn across(self) -> usize {
        1 - self.along()
    }
}

impl Tile {
    pub fn rect(&self) -> Option<Rect> {
        Some(Rect {
            origin: self.origin?.into(),
            size: self.size.into(),
        })
    }
}

impl Canvas {
    pub fn place_tiles(&mut self, viewport: Vec2) -> bool {
        if !self.adaptive_placement {
            self.adaptive_placement = true;
            if let Some(width) = self.layout_width {
                let columns = ((width - GAP) / (440. + GAP)).floor().max(1.);
                let original = Vec2::new(
                    ((width - (columns + 1.) * GAP) / columns).max(MIN_PANE.x),
                    DEFAULT_HEIGHT,
                );
                // Only replace untouched automatically sized shelves. A resized
                // board is an explicit user layout and stays where it is.
                if self.tiles.iter().all(|tile| {
                    tile.origin.is_none() || Vec2::from_array(tile.size).abs_diff_eq(original, 0.01)
                }) {
                    for tile in &mut self.tiles {
                        tile.origin = None;
                        tile.size = [0.; 2];
                    }
                    self.layout_width = None;
                }
            }
        }
        if self.tiles.iter().all(|tile| tile.origin.is_some()) {
            return false;
        }
        let width = *self
            .layout_width
            .get_or_insert(viewport.x.max(MIN_PANE.x + 2. * GAP));
        let readable_width = (viewport.y * 0.54).clamp(360., 530.);
        let columns = ((width - GAP) / (readable_width + GAP))
            .floor()
            .clamp(1., self.tiles.len().max(1) as f32);
        let default_width = ((width - (columns + 1.) * GAP) / columns).max(MIN_PANE.x);
        let rects = || self.tiles.iter().filter_map(Tile::rect);
        let mut row = rects().map(|rect| rect.origin.y).fold(GAP, f32::max);
        let mut right = rects()
            .filter(|rect| rect.end().y > row)
            .map(|rect| rect.end().x + GAP)
            .fold(GAP, f32::max);
        let mut bottom = rects().map(|rect| rect.end().y + GAP).fold(GAP, f32::max);
        for tile in self.tiles.iter_mut().filter(|tile| tile.origin.is_none()) {
            let [saved_width, saved_height] = tile.size;
            let size = Vec2::new(
                if saved_width > 0. {
                    saved_width
                } else {
                    default_width
                },
                if saved_height > 0. {
                    saved_height
                } else {
                    DEFAULT_HEIGHT
                },
            )
            .clamp(MIN_PANE, Vec2::splat(MAX_PANE));
            if right > GAP && right + size.x + GAP > width + 0.5 {
                row = bottom;
                right = GAP;
            }
            tile.origin = Some([right, row]);
            tile.size = size.to_array();
            right += size.x + GAP;
            bottom = bottom.max(row + size.y + GAP);
        }
        true
    }

    pub fn resize(&mut self, path: &str, axis: Axis, requested: f32) -> bool {
        let Some(index) = self.tiles.iter().position(|tile| tile.path == path) else {
            return false;
        };
        let Some(rect) = self.tiles[index].rect() else {
            return false;
        };
        let along = axis.along();
        let across = axis.across();
        let seam = rect.end()[along];
        let same = |a: f32, b: f32| (a - b).abs() <= 0.01;
        let overlaps = |first: Rect, second: Rect| {
            first.origin[across] < second.end()[across]
                && second.origin[across] < first.end()[across]
        };
        let rects: Vec<_> = self
            .tiles
            .iter()
            .enumerate()
            .filter_map(|(i, tile)| Some((i, tile.rect()?)))
            .collect();

        // A continuous divider can meet several panes on either side at a T-junction.
        let mut leading = vec![(index, rect)];
        let mut trailing = Vec::new();
        loop {
            let count = leading.len() + trailing.len();
            for &(index, other) in &rects {
                if same(other.origin[along], seam + GAP)
                    && !trailing.iter().any(|&(member, _)| member == index)
                    && leading.iter().any(|&(_, pane)| overlaps(pane, other))
                {
                    trailing.push((index, other));
                }
                if same(other.end()[along], seam)
                    && !leading.iter().any(|&(member, _)| member == index)
                    && trailing.iter().any(|&(_, pane)| overlaps(pane, other))
                {
                    leading.push((index, other));
                }
            }
            if leading.len() + trailing.len() == count {
                break;
            }
        }
        let minimum = MIN_PANE[along];
        let mut low = f32::NEG_INFINITY;
        let mut high = f32::INFINITY;
        for &(_, pane) in &leading {
            low = low.max(minimum - pane.size[along]);
            high = high.min(MAX_PANE - pane.size[along]);
        }
        for &(_, pane) in &trailing {
            low = low.max(pane.size[along] - MAX_PANE);
            high = high.min(pane.size[along] - minimum);
        }
        for &(index, other) in &rects {
            if other.origin[along] >= seam - 0.01
                && !trailing.iter().any(|&(member, _)| member == index)
                && leading.iter().any(|&(_, pane)| overlaps(pane, other))
            {
                high = high.min(other.origin[along] - seam - GAP);
            }
            if other.end()[along] <= seam + GAP + 0.01
                && !leading.iter().any(|&(member, _)| member == index)
                && trailing.iter().any(|&(_, pane)| overlaps(pane, other))
            {
                low = low.max(other.end()[along] - seam);
            }
        }
        let delta = (requested - rect.size[along]).clamp(low.min(0.), high.max(0.));
        if delta == 0. {
            return false;
        }
        for (index, _) in leading {
            self.tiles[index].size[along] += delta;
        }
        for (index, original) in trailing {
            let mut origin = original.origin;
            origin[along] += delta;
            self.tiles[index].origin = Some(origin.to_array());
            self.tiles[index].size[along] -= delta;
        }
        true
    }
}
