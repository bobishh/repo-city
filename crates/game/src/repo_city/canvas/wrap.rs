//! Visual rows share one projection for drawing, vertical scrolling and selection.
use std::{collections::VecDeque, ops::Range};

use super::{
    content::{Block, Content, Line},
    model::Viewport,
};

pub(super) const FONT_SIZE: f32 = 13.;
const MONOSPACE_ADVANCE: f32 = FONT_SIZE * 0.6;

pub(super) enum Row<'a> {
    Code(Line<'a>, Range<usize>),
    Gap(Range<usize>),
}

pub(super) fn code_rows(
    content: &Content,
    start: Viewport,
    width: usize,
) -> impl Iterator<Item = (Viewport, Row<'_>)> {
    std::iter::successors(content.block(start.row), |block| content.block(block.next)).flat_map(
        move |block| {
            let mut rows = fragments(block, width).peekable();
            let mut item = rows.next();
            while rows.peek().is_some_and(|(anchor, _)| *anchor <= start) {
                item = rows.next();
            }
            item.into_iter().chain(rows)
        },
    )
}

pub(super) fn scroll(content: &Content, start: Viewport, width: usize, delta: isize) -> Viewport {
    if delta >= 0 {
        return code_rows(content, start, width)
            .take(delta as usize + 1)
            .last()
            .map_or(start, |(anchor, _)| anchor);
    }

    let Some((mut anchor, _)) = code_rows(content, start, width).next() else {
        return start;
    };
    let mut steps = delta.unsigned_abs();
    loop {
        let Some(block) = content.block(anchor.row) else {
            return anchor;
        };
        let block_start = Viewport::at(block.row);
        let mut previous = VecDeque::new();
        for (position, _) in fragments(block, width).take_while(|(position, _)| *position < anchor)
        {
            if previous.len() == steps {
                previous.pop_front();
            }
            previous.push_back(position);
        }
        if previous.len() == steps {
            return previous[0];
        }
        steps -= previous.len();
        let Some(row) = block_start.row.checked_sub(1) else {
            return block_start;
        };
        // The next iteration considers all fragments of the preceding block.
        anchor = Viewport {
            row,
            continuation: usize::MAX,
        };
        if let Some(earlier) = content.block(row) {
            anchor.row = earlier.row;
        }
    }
}

fn fragments(block: Block<'_>, width: usize) -> impl Iterator<Item = (Viewport, Row<'_>)> {
    let mut gap = block.is_gap().then_some(block.row..block.next);
    let mut lines = block.lines.into_iter().flatten();
    let mut line = lines.next();
    let mut start = 0;
    let mut offset = 0;
    std::iter::from_fn(move || {
        let row = block.row;
        if let Some(gap) = gap.take() {
            return Some((Viewport::at(row), Row::Gap(gap)));
        }
        let code = line?;
        let limit = width as f32 - prefix_columns(code.line + 1) as f32 * MONOSPACE_ADVANCE;
        let end = start + fitting_bytes(&code.text[start..], limit);
        let result = (
            Viewport {
                row,
                continuation: offset + start,
            },
            Row::Code(code, start..end),
        );
        if end == code.text.len() {
            offset += end + 1;
            line = lines.next();
            start = 0;
        } else {
            start = end;
        }
        Some(result)
    })
}

fn fitting_bytes(text: &str, limit: f32) -> usize {
    let mut used = 0.;
    let mut end = 0;
    let mut word_end = None;
    let mut has_text = false;
    for (byte, ch) in text.char_indices() {
        let advance = match ch {
            '\t' => 4. * MONOSPACE_ADVANCE,
            ch if ch.is_ascii() => MONOSPACE_ADVANCE,
            ch => super::super::code_texture::source_advance(ch) * FONT_SIZE / 20.,
        };
        used += advance;
        if used > limit && end != 0 && advance > 0. {
            return word_end.unwrap_or(end);
        }
        end = byte + ch.len_utf8();
        if ch.is_whitespace() {
            if has_text {
                word_end = Some(end);
            }
        } else {
            has_text = true;
        }
    }
    end
}

pub(super) fn prefix_columns(number: usize) -> usize {
    (number.ilog10() as usize + 1).max(5) + 4
}

pub(super) fn anchor(content: &Content, row: usize, side: Option<bool>) -> Viewport {
    let mut position = Viewport::at(row);
    if side == Some(false)
        && let Some(Block {
            lines: [Some(before), Some(_)],
            ..
        }) = content.block(row)
    {
        position.continuation = before.text.len() + 1;
    }
    position
}
