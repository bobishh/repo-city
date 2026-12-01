use super::*;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Content {
    blobs: Option<(Option<repo_world::Blob>, Option<repo_world::Blob>)>,
    before: Option<String>,
    retry_pending: bool,
    excerpts: Vec<Range<usize>>,
    pub(super) revision: u64,
    pub(super) rows: Rows,
}

#[derive(Clone, Copy)]
pub(super) struct Line<'a> {
    pub line: usize,
    pub section: usize,
    pub before: bool,
    pub mark: char,
    pub text: &'a str,
}

pub(super) struct Block<'a> {
    pub row: usize,
    pub next: usize,
    pub lines: [Option<Line<'a>>; 2],
}

impl Block<'_> {
    pub fn is_gap(&self) -> bool {
        self.lines.iter().all(Option::is_none)
    }
}

#[derive(Default)]
pub(super) enum Rows {
    #[default]
    Missing,
    Error(String),
    Source(Vec<String>),
    Diff(Comparison),
}

impl Content {
    pub(super) fn metadata_only(&self) -> bool {
        matches!(&self.rows, Rows::Error(message) if message.ends_with("metadata only"))
    }

    fn changed(&mut self) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static REVISION: AtomicU64 = AtomicU64::new(1);
        self.revision = REVISION.fetch_add(1, Ordering::Relaxed);
    }

    fn set_rows(&mut self, rows: Rows) {
        if !matches!(
            (&self.rows, &rows),
            (Rows::Missing, Rows::Missing) | (Rows::Error(_), Rows::Error(_))
        ) || matches!((&self.rows, &rows), (Rows::Error(previous), Rows::Error(next)) if previous != next)
        {
            self.changed();
        }
        self.rows = rows;
    }

    pub(super) fn matches(&self, file: Option<&repo_world::File>) -> bool {
        match file {
            Some(file) => self
                .blobs
                .as_ref()
                .is_some_and(|(before, after)| before == &file.before && after == &file.after),
            None => self.blobs.is_none() && matches!(self.rows, Rows::Missing),
        }
    }

    pub(super) fn refresh(&mut self, repo: &Repository, path: &str) {
        let Some(index) = repo
            .files
            .binary_search_by(|file| file.path.as_str().cmp(path))
            .ok()
        else {
            self.blobs = None;
            self.before = None;
            self.set_rows(Rows::Missing);
            return;
        };
        let file = &repo.files[index];
        let same_blobs = self.matches(Some(file));
        let retry = std::mem::take(&mut self.retry_pending);
        if same_blobs && !retry {
            return;
        }
        if !same_blobs {
            self.excerpts.clear();
            self.before = None;
        }
        self.blobs = Some((file.before.clone(), file.after.clone()));
        if file
            .before
            .iter()
            .chain(file.after.iter())
            .any(|blob| blob.size > repo_world::ASSET_BYTES_LIMIT)
        {
            self.set_rows(Rows::Error(
                "Source exceeds the 16 MiB preview limit.".into(),
            ));
            return;
        }
        let read = |before, present| {
            if present {
                repo.source(index, before)
            } else {
                Ok(String::new())
            }
        };
        let rows = if file.change == Change::Unchanged {
            repo.source(index, file.after.is_none())
                .map(|source| Rows::Source(source.lines().map(str::to_owned).collect()))
        } else {
            if self.before.is_none() {
                match read(true, file.before.is_some()) {
                    Ok(source) => self.before = Some(source),
                    Err(error) => {
                        self.set_rows(Rows::Error(error));
                        return;
                    }
                }
            }
            read(false, file.after.is_some())
                .and_then(|after| {
                    Comparison::new(path, self.before.as_deref().unwrap_or_default(), &after)
                })
                .map(Rows::Diff)
        };
        self.set_rows(rows.unwrap_or_else(Rows::Error));
        if let Rows::Diff(diff) = &self.rows {
            self.excerpts = excerpt_rows(diff);
        }
        if !self.pending() {
            self.before = None;
        }
    }

    pub(super) fn block(&self, row: usize) -> Option<Block<'_>> {
        match &self.rows {
            Rows::Source(lines) => Some(Block {
                row,
                next: row + 1,
                lines: [
                    Some(Line {
                        line: row,
                        section: 0,
                        before: false,
                        mark: ' ',
                        text: lines.get(row)?,
                    }),
                    None,
                ],
            }),
            Rows::Diff(diff) if !self.excerpts.is_empty() => {
                let item = diff.rows.get(row)?;
                let index = self.excerpts.partition_point(|range| range.end <= row);
                let next_excerpt = self.excerpts.get(index);
                if let Some(excerpt) = next_excerpt.filter(|range| range.contains(&row)) {
                    Some(Block {
                        row,
                        next: row + 1,
                        lines: [
                            item.before
                                .filter(|_| item.changed || item.after.is_none())
                                .map(|line| Line {
                                    line,
                                    section: excerpt.start,
                                    before: true,
                                    mark: if item.changed { '-' } else { ' ' },
                                    text: &diff.before[line].text,
                                }),
                            item.after.map(|line| Line {
                                line,
                                section: excerpt.start,
                                before: false,
                                mark: if item.changed { '+' } else { ' ' },
                                text: &diff.after[line].text,
                            }),
                        ],
                    })
                } else {
                    Some(Block {
                        row: index
                            .checked_sub(1)
                            .map_or(0, |previous| self.excerpts[previous].end),
                        next: next_excerpt.map_or(diff.rows.len(), |range| range.start),
                        lines: [None, None],
                    })
                }
            }
            _ => None,
        }
    }

    pub(super) fn first_visible(&self, tile: &model::Tile) -> model::Viewport {
        if tile.positioned {
            let row = tile.viewport.row.min(self.len().saturating_sub(1));
            if row == tile.viewport.row {
                tile.viewport
            } else {
                model::Viewport::at(row)
            }
        } else {
            model::Viewport::default()
        }
    }

    pub(super) fn expand(&mut self, gap: Range<usize>) -> bool {
        if gap.is_empty() || gap.end > self.len() || self.excerpts.is_empty() {
            return false;
        }
        if self
            .excerpts
            .iter()
            .any(|range| range.start <= gap.start && range.end >= gap.end)
        {
            return false;
        }
        merge_range(&mut self.excerpts, gap);
        self.changed();
        true
    }

    pub(super) fn expose(&mut self, row: usize) {
        let first = self.excerpts.partition_point(|range| range.end <= row);
        if self
            .excerpts
            .get(first)
            .is_some_and(|range| range.contains(&row))
        {
            return;
        }
        let before = first
            .checked_sub(1)
            .map_or(0, |index| self.excerpts[index].end);
        let after = self
            .excerpts
            .get(first)
            .map_or(self.len(), |range| range.start);
        // Explicit navigation needs local context, even far from a changed hunk.
        self.expand(row.saturating_sub(2).max(before)..row.saturating_add(3).min(after));
    }

    pub(super) fn pending(&self) -> bool {
        matches!(&self.rows, Rows::Error(error) if error.starts_with("Loading source from GitHub"))
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn retry_if_pending(&mut self) -> bool {
        self.retry_pending = self.pending();
        self.retry_pending
    }

    pub(super) fn row_at_line(&self, line: Option<usize>) -> usize {
        self.row_at_anchor(line, false)
    }

    pub(super) fn row_at_anchor(&self, line: Option<usize>, before: bool) -> usize {
        match &self.rows {
            Rows::Diff(diff) => {
                if let Some(line) = line {
                    let line = line.saturating_sub(1);
                    let in_side = |before| {
                        diff.rows.iter().position(|row| {
                            (if before { row.before } else { row.after }) == Some(line)
                        })
                    };
                    in_side(before)
                        .or_else(|| in_side(!before))
                        .unwrap_or_else(|| diff.hunks.last().map_or(0, |hunk| hunk.row))
                } else {
                    diff.hunks.first().map_or(0, |hunk| hunk.row)
                }
            }
            Rows::Source(lines) => line
                .unwrap_or(1)
                .saturating_sub(1)
                .min(lines.len().saturating_sub(1)),
            _ => 0,
        }
    }

    pub(super) fn len(&self) -> usize {
        match &self.rows {
            Rows::Diff(diff) => diff.rows.len(),
            Rows::Source(lines) => lines.len(),
            _ => 0,
        }
    }

    pub(super) fn hunk(&self, current: usize, next: bool) -> usize {
        let Rows::Diff(diff) = &self.rows else {
            return current;
        };
        if next {
            diff.hunks.iter().find(|hunk| hunk.row > current)
        } else {
            diff.hunks.iter().rev().find(|hunk| hunk.row < current)
        }
        .map_or(current, |hunk| hunk.row)
    }
}

fn excerpt_rows(diff: &Comparison) -> Vec<Range<usize>> {
    const CONTEXT: usize = 2;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (index, _) in diff.rows.iter().enumerate().filter(|(_, row)| row.changed) {
        let start = index.saturating_sub(CONTEXT);
        let end = (index + CONTEXT + 1).min(diff.rows.len());
        if let Some(previous) = ranges.last_mut()
            && previous.end >= start
        {
            previous.end = end;
        } else {
            ranges.push(start..end);
        }
    }
    ranges
}

fn merge_range(ranges: &mut Vec<Range<usize>>, interval: Range<usize>) {
    let first = ranges.partition_point(|range| range.end < interval.start);
    let end = ranges.partition_point(|range| range.start <= interval.end);
    let start = ranges
        .get(first)
        .filter(|_| first < end)
        .map_or(interval.start, |range| range.start.min(interval.start));
    let stop = end
        .checked_sub(1)
        .filter(|&i| i >= first)
        .map_or(interval.end, |i| ranges[i].end.max(interval.end));
    ranges.splice(first..end, std::iter::once(start..stop));
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) struct Worker {
    pending: Option<std::sync::Mutex<std::sync::mpsc::Receiver<Batch>>>,
}

#[cfg(not(target_arch = "wasm32"))]
type Batch = (Scope, Vec<(String, Content)>);

#[cfg(not(target_arch = "wasm32"))]
impl Worker {
    pub fn take(&mut self) -> Option<Batch> {
        match self.pending.as_mut()?.get_mut().ok()?.try_recv() {
            Ok(batch) => {
                self.pending = None;
                Some(batch)
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        }
    }

    pub fn schedule(&mut self, canvas: &Canvas, repo: &Repository, visible: &[(usize, String)]) {
        if self.pending.is_some() {
            return;
        }
        let paths = visible
            .iter()
            .filter(|(index, path)| {
                let file = canvas.model().tiles[*index].file(repo);
                !canvas
                    .contents
                    .get(path)
                    .is_some_and(|content| content.matches(file))
            })
            .take(6)
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        let repo = repo.clone();
        self.pending = Some(std::sync::Mutex::new(receive));
        std::thread::spawn(move || {
            let scope = Scope::for_repository(&repo);
            let rows = paths
                .into_iter()
                .map(|path| {
                    let mut content = Content::default();
                    content.refresh(&repo, &path);
                    (path, content)
                })
                .collect();
            let _ = send.send((scope, rows));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wrap::Row;

    fn lines(content: &Content, start: usize) -> impl Iterator<Item = Line<'_>> {
        wrap::code_rows(content, model::Viewport::at(start), 850).filter_map(|(_, row)| match row {
            Row::Code(line, _) => Some(line),
            Row::Gap(_) => None,
        })
    }

    #[test]
    fn excerpts_skip_unchanged_regions_and_keep_real_line_numbers() {
        let before = (0..45)
            .map(|line| format!("line {line}\n"))
            .collect::<String>();
        let after = before
            .replace("line 7\n", "new seven\n")
            .replace("line 35\n", "new thirty-five\n");
        let diff = Comparison::new("sample.txt", &before, &after).unwrap();
        let excerpts = excerpt_rows(&diff);
        let content = Content {
            rows: Rows::Diff(diff),
            excerpts,
            ..default()
        };
        assert_eq!(lines(&content, 0).next().unwrap().line, 5);
        assert!(!lines(&content, 0).any(|row| row.line == 20));
        assert_eq!(
            wrap::scroll(&content, model::Viewport::at(9), 850, 2).row,
            33
        );
        assert_ne!(
            lines(&content, 0).next().unwrap().section,
            lines(&content, 33).next().unwrap().section
        );
        assert!(lines(&content, 33).any(|row| row.line == 35 && row.mark == '+'));
    }

    #[test]
    fn expanding_a_gap_preserves_source_line_numbers_and_joins_sections() {
        let before = (0..45)
            .map(|line| format!("line {line}\n"))
            .collect::<String>();
        let after = before
            .replace("line 7\n", "new seven\n")
            .replace("line 35\n", "new thirty-five\n");
        let diff = Comparison::new("sample.txt", &before, &after).unwrap();
        let excerpts = excerpt_rows(&diff);
        let mut content = Content {
            rows: Rows::Diff(diff),
            excerpts,
            ..default()
        };
        assert!(
            wrap::code_rows(&content, model::Viewport::default(), 850)
                .any(|(_, row)| matches!(row, Row::Gap(gap) if gap == (10..33)))
        );
        assert!(content.expand(10..33));
        assert!(!content.expand(10..33));
        let lines = lines(&content, 0).collect::<Vec<_>>();
        assert_eq!(
            lines.iter().find(|row| row.line == 20).unwrap().text,
            "line 20"
        );
        assert_eq!(
            lines.first().unwrap().section,
            lines.last().unwrap().section
        );
    }

    #[test]
    fn inserted_lines_preserve_both_anchor_coordinates() {
        let content = Content {
            rows: Rows::Diff(
                Comparison::new("file.txt", "first\nsecond\n", "inserted\nfirst\nsecond\n")
                    .unwrap(),
            ),
            ..default()
        };
        assert_eq!(content.row_at_anchor(Some(2), true), 2);
        assert_eq!(content.row_at_anchor(Some(2), false), 1);
    }

    #[test]
    fn long_diff_fragments_scroll_and_keep_both_source_anchors() {
        let before = format!("\t{}old_end", "café→".repeat(90));
        let after = format!("\t{}new_end", "café→".repeat(90));
        let diff = Comparison::new("long.txt", &before, &after).unwrap();
        let content = Content {
            excerpts: excerpt_rows(&diff),
            rows: Rows::Diff(diff),
            ..default()
        };
        let start = model::Viewport::default();
        let width = 300;
        let rows = wrap::code_rows(&content, start, width).collect::<Vec<_>>();
        let merge_side = |before| {
            rows.iter()
                .filter_map(|(_, row)| match row {
                    Row::Code(line, bytes) if line.before == before => {
                        assert_eq!(line.line, 0);
                        Some(&line.text[bytes.clone()])
                    }
                    _ => None,
                })
                .collect::<String>()
        };
        assert_eq!(merge_side(true), before);
        assert_eq!(merge_side(false), after);
        let after_anchor = wrap::anchor(&content, 0, Some(false));
        let (_, Row::Code(line, bytes)) = wrap::code_rows(&content, after_anchor, width)
            .next()
            .unwrap()
        else {
            panic!("after-side anchor lost the changed line");
        };
        assert!(!line.before);
        assert_eq!(bytes.start, 0);
        let end = wrap::scroll(&content, start, width, isize::try_from(rows.len()).unwrap());
        assert_eq!(end, rows.last().unwrap().0);
        assert_eq!(
            wrap::scroll(&content, end, width, -3),
            rows[rows.len() - 4].0
        );
        assert_eq!(wrap::scroll(&content, end, width, -1000), start);
        let (_, Row::Code(line, _)) = wrap::code_rows(&content, end, 450).next().unwrap() else {
            panic!("resized viewport lost the changed line");
        };
        assert!(!line.before);
        assert_eq!(line.line, 0);
    }
}
